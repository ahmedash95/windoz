//! The end of every refresh session: reconcile, callbacks, normalize, lay out visible workspaces,
//! hide invisible ones in a corner, diff against the last applied frames, sync native focus,
//! status and persistence.
//!
//! Ported in spirit from AeroSpace (MIT), Sources/AppBundle/layout/refresh.swift.

use std::collections::BTreeSet;

use windoz_types::{Effect, PlatformQuery, Rect, WindowId};

use crate::model::Place;
use crate::monitors::HideCorner;
use crate::state::State;

impl State {
    /// Remember what the platform focus is before the session mutates the model.
    pub fn begin_session(&mut self) {
        self.session_start_focus = self.focused_window();
    }

    pub fn finish_session(&mut self, q: &dyn PlatformQuery) {
        if !self.started {
            self.push_status();
            return;
        }
        self.apply_native_focus();
        self.ensure_visible_workspaces();
        if self.enabled {
            self.reconcile_ghosts();
        }
        self.gc_workspaces();
        self.check_focus_changes(q);
        self.run_pending_mode_callbacks(q);
        self.normalize_all();
        self.layout_all();
        self.sync_native_focus();
        self.push_status();
        self.save_memory();
    }

    fn sync_native_focus(&mut self) {
        let f = self.focused_window();
        if self.enabled && f != self.session_start_focus && f != self.native_focus {
            if let Some(w) = f {
                self.effect(Effect::FocusWindow { id: w });
                self.native_focus = Some(w);
            }
        }
        self.session_start_focus = f;
        for w in std::mem::take(&mut self.pending_raise) {
            self.effect(Effect::RaiseWindow { id: w });
        }
    }

    /// Frame of a floating window placed back on monitor `m` (restore from the hidden corner, or
    /// follow its workspace to another monitor), keeping its proportional position.
    fn place_floating_on_monitor(&self, frame: Rect, prop: Option<(f64, f64)>, m: usize) -> Rect {
        let mr = self.monitors[m].rect();
        let (px, py) = match prop {
            Some(p) => p,
            None => {
                let src = self.monitors[self.monitor_approx(frame.center())].rect();
                (
                    (frame.x - src.x) / src.width.max(1.0),
                    (frame.y - src.y) / src.height.max(1.0),
                )
            }
        };
        let mut x = mr.x + mr.width * px;
        let mut y = mr.y + mr.height * py;
        x = x.clamp(mr.min_x(), (mr.max_x() - frame.width).max(mr.min_x()));
        y = y.clamp(mr.min_y(), (mr.max_y() - frame.height).max(mr.min_y()));
        Rect::new(x.round(), y.round(), frame.width, frame.height)
    }

    fn lay_out_workspace_on(&mut self, ws: &str, m: usize, frames: &mut Vec<(WindowId, Rect)>) {
        let rect = self.workspace_rect(m);
        let gaps = self.gaps_for_monitor(m);
        let padding = self.config.accordion_padding as f64;
        let floating = self
            .workspaces
            .get(ws)
            .map(|x| x.tree.floating_windows())
            .unwrap_or_default();
        for f in floating {
            let Some(frame) = self
                .workspaces
                .get(ws)
                .and_then(|x| x.tree.floating_frame(f))
            else {
                continue;
            };
            let prop = self.windows.get(&f).and_then(|w| w.hidden_pos);
            let on_other_monitor = self.monitor_approx(frame.center()) != m;
            if prop.is_some() || on_other_monitor {
                let new = self.place_floating_on_monitor(frame, prop, m);
                if let Some(x) = self.workspaces.get_mut(ws) {
                    x.tree.set_floating_frame(f, new);
                }
            }
        }
        let Some(wsr) = self.workspaces.get(ws) else {
            return;
        };
        let out = wsr.tree.layout(rect, &gaps, padding);
        for (id, r) in out {
            if let Some(w) = self.windows.get_mut(&id) {
                if w.hidden_pos.take().is_some() {
                    // Back from the corner: its on-screen flag is stale until the platform
                    // reports again.
                    w.info.is_on_screen = true;
                }
            }
            frames.push((id, r));
        }
    }

    fn hide_workspace(&mut self, ws: &str, frames: &mut Vec<(WindowId, Rect)>) {
        let m = self.workspace_monitor(ws);
        let corner = self.hide_corner(m);
        let vr = self.workspace_rect(m);
        let ids = self
            .workspaces
            .get(ws)
            .map(|x| x.tree.all_windows())
            .unwrap_or_default();
        for id in ids {
            let floating_frame = self
                .workspaces
                .get(ws)
                .and_then(|x| x.tree.floating_frame(id));
            let Some(win) = self.windows.get(&id) else {
                continue;
            };
            let current = floating_frame
                .or(win.last_applied)
                .unwrap_or(win.info.frame);
            let prop = match win.hidden_pos {
                Some(p) => p,
                None => {
                    let src = self.monitors[self.monitor_approx(current.center())].rect();
                    (
                        (current.x - src.x) / src.width.max(1.0),
                        (current.y - src.y) / src.height.max(1.0),
                    )
                }
            };
            let (w, h) = (current.width, current.height);
            let (x, y) = match corner {
                HideCorner::BottomRight => (vr.max_x() - 1.0, vr.max_y() - 1.0),
                HideCorner::BottomLeft => (vr.min_x() + 1.0 - w, vr.max_y() - 1.0),
            };
            if let Some(win) = self.windows.get_mut(&id) {
                win.hidden_pos = Some(prop);
            }
            frames.push((id, Rect::new(x, y, w, h)));
        }
    }

    /// Lay out everything and emit `SetFrame` for frames that differ from the last applied ones.
    pub fn layout_all(&mut self) {
        let mut frames: Vec<(WindowId, Rect)> = Vec::new();
        if self.enabled {
            let mut shown = BTreeSet::new();
            for m in 0..self.monitors.len() {
                if let Some(ws) = self.visible_ws_of(m) {
                    shown.insert(ws.clone());
                    self.lay_out_workspace_on(&ws, m, &mut frames);
                }
            }
            let hidden: Vec<String> = self
                .workspaces
                .keys()
                .filter(|w| !shown.contains(*w))
                .cloned()
                .collect();
            for ws in hidden {
                self.hide_workspace(&ws, &mut frames);
            }
        } else {
            // Disabled: every window back on screen, each workspace on its monitor.
            let names: Vec<String> = self.workspaces.keys().cloned().collect();
            for ws in names {
                let m = self.workspace_monitor(&ws);
                self.lay_out_workspace_on(&ws, m, &mut frames);
            }
        }
        let dragging = self.drag.as_ref().map(|d| d.window);
        for (id, r) in frames {
            if Some(id) == dragging {
                continue;
            }
            let Some(win) = self.windows.get_mut(&id) else {
                continue;
            };
            if win.place != Place::Tree {
                continue;
            }
            if win
                .last_applied
                .map(|la| la.approx_eq(&r, 0.5))
                .unwrap_or(false)
            {
                continue;
            }
            win.last_applied = Some(r);
            self.out.effects.push(Effect::SetFrame { id, frame: r });
        }
    }

    /// Bring every window back on screen (quit).
    pub fn shutdown(&mut self) {
        let was = self.enabled;
        self.enabled = false;
        self.layout_all();
        self.enabled = was;
        self.effect(Effect::RegisterHotkeys(Vec::new()));
        self.effect(Effect::SetMouseMoveTracking(false));
    }
}
