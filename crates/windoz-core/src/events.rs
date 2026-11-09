//! Platform events → model: app/window registration and removal, macOS special states
//! (minimized, hidden app, native fullscreen), frame changes, focus reports, monitors.

use std::collections::BTreeSet;

use windoz_tree::InsertPosition;
use windoz_types::{
    AppInfo, Effect, MonitorInfo, Pid, PlatformEvent, PlatformQuery, WindowId, WindowInfo,
    WindowKind,
};

use crate::commands::Io;
use crate::model::{Anchor, Place, Slot, Win};
use crate::state::State;
use crate::Notice;

impl State {
    pub fn handle_platform_event(&mut self, ev: PlatformEvent, q: &dyn PlatformQuery) {
        if !self.started {
            match ev {
                PlatformEvent::Snapshot {
                    monitors,
                    apps,
                    windows,
                    focused_window,
                    focused_app,
                } => {
                    self.startup(monitors, apps, windows, focused_window, focused_app, q);
                }
                PlatformEvent::MonitorsChanged(ms) => self.set_monitor_infos(ms),
                other => tracing::debug!(?other, "event before the first snapshot ignored"),
            }
            return;
        }
        match ev {
            PlatformEvent::Snapshot {
                monitors,
                apps,
                windows,
                focused_window,
                focused_app,
            } => {
                self.resync(monitors, apps, windows, focused_window, focused_app, q);
            }
            PlatformEvent::AppLaunched(info) => {
                self.apps.insert(info.pid, info);
            }
            PlatformEvent::AppTerminated { pid } => {
                let ids: Vec<WindowId> = self
                    .windows
                    .values()
                    .filter(|w| w.info.pid == pid)
                    .map(|w| w.id())
                    .collect();
                for id in ids {
                    self.remove_window(id);
                }
                self.apps.remove(&pid);
                if self.active_app == Some(pid) {
                    self.active_app = None;
                }
            }
            PlatformEvent::AppActivated { pid } => self.active_app = Some(pid),
            PlatformEvent::AppHidden { pid } => self.set_app_hidden(pid, true),
            PlatformEvent::AppShown { pid } => self.set_app_hidden(pid, false),
            PlatformEvent::WindowCreated(info) => {
                if self.windows.contains_key(&info.id) {
                    self.update_window_info(info);
                } else {
                    self.register_window(info, q);
                }
            }
            PlatformEvent::WindowDestroyed { id } => self.remove_window(id),
            PlatformEvent::FocusChanged { window, pid } => {
                self.native_focus = window;
                self.native_focus_dirty = true;
                if pid.is_some() {
                    self.active_app = pid;
                }
            }
            PlatformEvent::WindowFrameChanged {
                id,
                frame,
                mouse_down,
            } => self.on_frame_changed(id, frame, mouse_down),
            PlatformEvent::WindowMinimized { id } => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.info.is_minimized = true;
                }
                self.sync_window_state(id);
            }
            PlatformEvent::WindowDeminimized { id } => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.info.is_minimized = false;
                }
                self.sync_window_state(id);
            }
            PlatformEvent::WindowNativeFullscreenChanged { id, fullscreen } => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.info.is_native_fullscreen = fullscreen;
                }
                self.sync_window_state(id);
            }
            PlatformEvent::WindowTitleChanged { id, title } => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.info.title = title;
                }
            }
            PlatformEvent::OnScreenChanged { on_screen } => {
                let set: BTreeSet<WindowId> = on_screen.into_iter().collect();
                for w in self.windows.values_mut() {
                    w.info.is_on_screen = set.contains(&w.info.id);
                }
            }
            PlatformEvent::MonitorsChanged(ms) => self.on_monitors_changed(ms, q),
            PlatformEvent::MouseUp { position } => self.on_mouse_up(position),
            PlatformEvent::MouseMoved { position } => self.on_mouse_moved(position),
            PlatformEvent::Hotkey { id } => {
                self.handle_hotkey(id, q);
            }
            PlatformEvent::AccessibilityBroken { apps } => {
                self.notice(Notice::AccessibilityBroken { apps });
            }
            PlatformEvent::AccessibilityRecovered => self.notice(Notice::AccessibilityRecovered),
            PlatformEvent::SystemWillSleep => {}
            PlatformEvent::SystemDidWake => self.effect(Effect::Resync),
        }
    }

    fn set_app_hidden(&mut self, pid: Pid, hidden: bool) {
        if let Some(a) = self.apps.get_mut(&pid) {
            a.is_hidden = hidden;
        }
        if hidden && self.config.automatically_unhide_macos_hidden_apps {
            self.effect(Effect::UnhideApp { pid });
            return;
        }
        let ids: Vec<WindowId> = self
            .windows
            .values()
            .filter(|w| w.info.pid == pid)
            .map(|w| w.id())
            .collect();
        for id in ids {
            self.sync_window_state(id);
        }
    }

    fn app_is_hidden(&self, pid: Pid) -> bool {
        self.apps.get(&pid).map(|a| a.is_hidden).unwrap_or(false)
    }

    /// Bring the window's place in line with its macOS state (AeroSpace
    /// `normalizeLayoutReason`).
    pub fn sync_window_state(&mut self, id: WindowId) {
        let Some(win) = self.windows.get(&id) else {
            return;
        };
        if win.place == Place::Popup {
            return;
        }
        let fullscreen = win.info.is_native_fullscreen;
        let minimized = !fullscreen && win.info.is_minimized;
        let hidden = !fullscreen
            && !minimized
            && !self.config.automatically_unhide_macos_hidden_apps
            && self.app_is_hidden(win.info.pid);
        let want = if fullscreen {
            Some(Place::NativeFullscreen)
        } else if minimized {
            Some(Place::Minimized)
        } else if hidden {
            Some(Place::HiddenApp)
        } else {
            None
        };
        match (want, win.place) {
            (Some(p), cur) if cur != p => {
                if cur != Place::Tree && cur != Place::Ghost {
                    self.exit_special(id);
                }
                self.enter_special(id, p);
            }
            (None, Place::NativeFullscreen | Place::Minimized | Place::HiddenApp) => {
                self.exit_special(id)
            }
            _ => {}
        }
    }

    /// Insert position for a new tiling window: next to the workspace's most recent window
    /// (AeroSpace `unbindAndGetBindingDataForNewTilingWindow`).
    pub fn new_tiling_position(&self, ws: &str) -> InsertPosition {
        match self.workspaces.get(ws) {
            Some(wsr) => wsr.tree.default_insert_position(),
            None => InsertPosition::AppendToRoot,
        }
    }

    /// Put a window into a workspace tree according to its kind.
    pub fn attach_window(&mut self, id: WindowId, ws: &str, floating: bool) {
        self.ensure_ws(ws);
        let pos = self.new_tiling_position(ws);
        let Some(win) = self.windows.get_mut(&id) else {
            return;
        };
        win.workspace = Some(ws.to_string());
        win.last_workspace = Some(ws.to_string());
        win.place = Place::Tree;
        let frame = win.info.frame;
        if floating {
            win.last_applied = Some(frame);
        }
        if let Some(wsr) = self.workspaces.get_mut(ws) {
            if floating {
                wsr.tree.insert_floating(id, frame);
            } else {
                wsr.tree.insert_tiling(id, pos);
            }
        }
    }

    /// A window appeared after startup: place it, run `on-window-detected`, app workspace memory
    /// and the workspace's layout preset — all before the first layout, so nothing flashes.
    pub fn register_window(&mut self, info: WindowInfo, q: &dyn PlatformQuery) {
        let id = info.id;
        let kind = info.kind;
        let mut win = Win::new(info);
        if kind == WindowKind::Popup {
            win.place = Place::Popup;
            self.windows.insert(id, win);
            return;
        }
        win.place = Place::Tree;
        self.windows.insert(id, win);
        if let Some(slot) = self.take_forgotten(id) {
            self.restore_slot(id, slot);
            return;
        }
        let ws = self.live_focus().workspace;
        self.attach_window(id, &ws, kind == WindowKind::Dialog);
        self.sync_window_state(id);
        let mut io = Io::default();
        let (_, stopped) = self.run_on_window_detected(id, &mut io, q);
        if !stopped && self.windows.contains_key(&id) {
            self.place_by_app_memory(id, &ws);
        }
        if let Some(final_ws) = self
            .windows
            .get(&id)
            .filter(|w| w.place == Place::Tree)
            .and_then(|w| w.workspace.clone())
        {
            let floating = self
                .workspaces
                .get(&final_ws)
                .map(|x| x.tree.is_floating(id))
                .unwrap_or(true);
            if !floating {
                self.reapply_remembered_preset(&final_ws);
            }
        }
    }

    pub fn update_window_info(&mut self, info: WindowInfo) {
        let id = info.id;
        if let Some(w) = self.windows.get_mut(&id) {
            let frame = w.info.frame;
            w.info = WindowInfo { frame, ..info };
        }
        self.sync_window_state(id);
    }

    /// Max windows `forgotten` keeps.
    const FORGOTTEN_MAX: usize = 128;

    fn take_forgotten(&mut self, id: WindowId) -> Option<Slot> {
        let i = self.forgotten.iter().position(|(w, _)| *w == id)?;
        self.forgotten.remove(i).map(|(_, slot)| slot)
    }

    /// A window we forgot came back with the same id. Window ids are never reused, so it's the
    /// same window: macOS only reported it gone (e.g. its app was busy or its accessibility
    /// element was replaced after a display change). Put it back where it was instead of on
    /// the focused workspace, and skip new-window rules and app placement: they already ran.
    fn restore_slot(&mut self, id: WindowId, slot: Slot) {
        let ws = slot.workspace;
        self.ensure_ws(&ws);
        let pos = match slot.anchor {
            Some(a)
                if self
                    .workspaces
                    .get(&ws)
                    .is_some_and(|x| x.tree.contains(a.target()) && !x.tree.is_floating(a.target())) =>
            {
                a.to_insert()
            }
            _ => self.new_tiling_position(&ws),
        };
        let Some(win) = self.windows.get_mut(&id) else {
            return;
        };
        win.workspace = Some(ws.clone());
        win.last_workspace = Some(ws.clone());
        win.place = Place::Tree;
        if let Some(frame) = slot.floating {
            win.last_applied = Some(frame);
        }
        let pid = win.info.pid;
        if let Some(wsr) = self.workspaces.get_mut(&ws) {
            match slot.floating {
                Some(frame) => wsr.tree.insert_floating(id, frame),
                None => wsr.tree.insert_tiling(id, pos),
            }
        }
        self.sync_window_state(id);
        if slot.floating.is_none() {
            self.reapply_remembered_preset(&ws);
        }
        let app = self.app_key(pid);
        self.notice(Notice::PlacementLog(format!(
            "window came back {app} ({id}): -> {ws}"
        )));
    }

    /// Where a window sits now, for `forgotten`.
    fn slot_of(&self, win: &Win) -> Option<Slot> {
        let ws = win.workspace.clone().or_else(|| win.last_workspace.clone())?;
        let id = win.id();
        let tree = self.workspaces.get(&ws).map(|w| &w.tree);
        match tree {
            Some(t) if t.contains(id) => {
                if t.is_floating(id) {
                    return Some(Slot {
                        workspace: ws,
                        anchor: None,
                        floating: t.floating_frame(id),
                    });
                }
                let order = t.tiling_windows();
                let i = order.iter().position(|w| *w == id)?;
                let anchor = if i > 0 {
                    Some(Anchor::After(order[i - 1]))
                } else {
                    order.get(1).map(|n| Anchor::Before(*n))
                };
                Some(Slot {
                    workspace: ws,
                    anchor,
                    floating: None,
                })
            }
            // Special states (ghost, minimized, hidden app) keep their own anchor.
            _ => Some(Slot {
                workspace: ws,
                anchor: win.anchor,
                floating: if win.prev_floating { win.saved_frame } else { None },
            }),
        }
    }

    /// Forget a window (destroyed, closed, app quit).
    pub fn remove_window(&mut self, id: WindowId) {
        if let Some(slot) = self
            .windows
            .get(&id)
            .filter(|w| w.is_managed())
            .and_then(|w| self.slot_of(w))
        {
            if self.forgotten.len() >= Self::FORGOTTEN_MAX {
                self.forgotten.pop_front();
            }
            self.forgotten.push_back((id, slot));
        }
        let Some(win) = self.windows.remove(&id) else {
            return;
        };
        if let Some(ws) = &win.workspace {
            if let Some(wsr) = self.workspaces.get_mut(ws) {
                wsr.tree.remove(id);
            }
        }
        if self.drag.as_ref().map(|d| d.window) == Some(id) {
            self.drag = None;
        }
        if self.native_focus == Some(id) {
            self.native_focus = None;
        }
        if self.focus.window == Some(id) {
            let f = self.workspace_live_focus(&self.focus.workspace.clone());
            self.focus.window = f.window;
        }
    }

    /// Take a window out of its tree into a special state, remembering how to put it back.
    pub fn enter_special(&mut self, id: WindowId, place: Place) {
        let Some(win) = self.windows.get(&id) else {
            return;
        };
        if win.place == place || win.place == Place::Popup {
            return;
        }
        if win.place == Place::Tree {
            let ws = win.workspace.clone();
            let mut prev_floating = false;
            let mut anchor = None;
            let mut saved = None;
            if let Some(wsr) = ws.as_ref().and_then(|w| self.workspaces.get_mut(w)) {
                prev_floating = wsr.tree.is_floating(id);
                if prev_floating {
                    saved = wsr.tree.floating_frame(id);
                } else {
                    let order = wsr.tree.tiling_windows();
                    if let Some(i) = order.iter().position(|w| *w == id) {
                        anchor = if i > 0 {
                            Some(Anchor::After(order[i - 1]))
                        } else {
                            order.get(1).map(|n| Anchor::Before(*n))
                        };
                    }
                }
                wsr.tree.remove(id);
            }
            if let Some(w) = self.windows.get_mut(&id) {
                w.prev_floating = prev_floating;
                w.anchor = anchor;
                w.saved_frame = saved;
            }
        }
        if let Some(w) = self.windows.get_mut(&id) {
            w.place = place;
            w.hidden_pos = None;
            w.last_applied = None;
            if place == Place::Minimized {
                if w.workspace.is_some() {
                    w.last_workspace = w.workspace.clone();
                }
                w.workspace = None;
            }
        }
        if self.focus.window == Some(id) && self.window_visual_workspace(id).is_none() {
            let f = self.workspace_live_focus(&self.focus.workspace.clone());
            self.focus.window = f.window;
        }
    }

    /// Put a special-state window back into a tree (AeroSpace
    /// `exitMacOsNativeUnconventionalState`). Minimized windows land on the focused workspace.
    pub fn exit_special(&mut self, id: WindowId) {
        let Some(win) = self.windows.get(&id) else {
            return;
        };
        if matches!(win.place, Place::Tree | Place::Popup) {
            return;
        }
        let ws = match (&win.workspace, win.place) {
            (Some(ws), p) if p != Place::Minimized => ws.clone(),
            _ => self.live_focus().workspace,
        };
        let prev_floating = win.prev_floating;
        let anchor = win.anchor;
        let saved = win.saved_frame.unwrap_or(win.info.frame);
        self.ensure_ws(&ws);
        let pos =
            match anchor {
                Some(a)
                    if self.workspaces.get(&ws).map(|x| {
                        x.tree.contains(a.target()) && !x.tree.is_floating(a.target())
                    }) == Some(true) =>
                {
                    a.to_insert()
                }
                _ => self.new_tiling_position(&ws),
            };
        if let Some(w) = self.windows.get_mut(&id) {
            w.place = Place::Tree;
            w.workspace = Some(ws.clone());
            w.last_workspace = Some(ws.clone());
            w.anchor = None;
            w.saved_frame = None;
            w.last_applied = if prev_floating { Some(saved) } else { None };
        }
        if let Some(wsr) = self.workspaces.get_mut(&ws) {
            if prev_floating {
                wsr.tree.insert_floating(id, saved);
            } else {
                wsr.tree.insert_tiling(id, pos);
            }
        }
    }

    fn on_frame_changed(&mut self, id: WindowId, frame: windoz_types::Rect, mouse_down: bool) {
        let Some(win) = self.windows.get_mut(&id) else {
            return;
        };
        win.info.frame = frame;
        if !self.enabled || win.place != Place::Tree || win.hidden_pos.is_some() {
            return;
        }
        let own = win
            .last_applied
            .map(|la| la.approx_eq(&frame, 1.0))
            .unwrap_or(false);
        let Some(ws) = win.workspace.clone() else {
            return;
        };
        let floating = self
            .workspaces
            .get(&ws)
            .map(|x| x.tree.is_floating(id))
            .unwrap_or(false);
        if floating {
            if own {
                return;
            }
            if let Some(w) = self.windows.get_mut(&id) {
                w.last_applied = Some(frame);
            }
            if let Some(wsr) = self.workspaces.get_mut(&ws) {
                wsr.tree.set_floating_frame(id, frame);
            }
            // AeroSpace `moveFloatingWindow`: a floating window dragged onto another monitor
            // joins that monitor's visible workspace.
            if self.is_ws_visible(&ws) {
                let m = self.monitor_approx(frame.center());
                let target = self.active_workspace_of(m);
                if target != ws {
                    self.place_window_on_workspace(id, &target, InsertPosition::AppendToRoot);
                    if let Some(wsr) = self.workspaces.get_mut(&target) {
                        wsr.tree.set_floating_frame(id, frame);
                    }
                }
            }
            return;
        }
        if own {
            return;
        }
        if mouse_down {
            if self.drag.is_none() {
                let start = self.windows.get(&id).and_then(|w| w.last_applied);
                self.drag = Some(crate::mouse::Drag { window: id, start });
            }
            return;
        }
        // The app moved/resized itself: re-apply our frame once per desired frame.
        if let Some(w) = self.windows.get_mut(&id) {
            if w.reapplied != w.last_applied {
                w.reapplied = w.last_applied;
                w.last_applied = None;
            }
        }
    }

    /// Apply a platform focus report to the model.
    pub fn apply_native_focus(&mut self) {
        if !self.native_focus_dirty {
            return;
        }
        self.native_focus_dirty = false;
        let Some(w) = self.native_focus else { return };
        let Some(win) = self.windows.get_mut(&w) else {
            return;
        };
        if !win.is_managed() {
            return;
        }
        // A focused window is drawn: it can't be a ghost.
        win.info.is_on_screen = true;
        if win.place == Place::Ghost {
            self.exit_special(w);
        }
        if self.focused_window() != Some(w) {
            self.focus_window(w);
        }
    }

    pub fn on_monitors_changed(&mut self, ms: Vec<MonitorInfo>, _q: &dyn PlatformQuery) {
        let before: Vec<MonitorInfo> = self.monitors.iter().map(|m| m.info.clone()).collect();
        self.set_monitor_infos(ms);
        let after: Vec<MonitorInfo> = self.monitors.iter().map(|m| m.info.clone()).collect();
        if before == after {
            return;
        }
        self.rearrange_workspaces_on_monitors();
        self.ensure_visible_workspaces();
        self.keep_focused_workspace_visible();
        for w in self.windows.values_mut() {
            w.last_applied = None;
        }
        if self.config.remember_monitor_setups {
            let id = self.setup_id();
            if self.memory.active_setup.as_deref() != Some(id.as_str()) {
                self.apply_monitor_setup(&id, true);
                if let Some(w) = self.native_focus {
                    if self.window_visual_workspace(w).is_some() {
                        self.focus_window(w);
                    }
                }
            }
        }
        self.reapply_all_presets();
    }

    /// Reconcile with a fresh snapshot after startup (wake, `Resync`).
    fn resync(
        &mut self,
        monitors: Vec<MonitorInfo>,
        apps: Vec<AppInfo>,
        windows: Vec<WindowInfo>,
        focused_window: Option<WindowId>,
        focused_app: Option<Pid>,
        q: &dyn PlatformQuery,
    ) {
        self.on_monitors_changed(monitors, q);
        let new_pids: BTreeSet<Pid> = apps.iter().map(|a| a.pid).collect();
        for pid in self.apps.keys().copied().collect::<Vec<_>>() {
            if !new_pids.contains(&pid) {
                self.apps.remove(&pid);
            }
        }
        let mut hidden_changed = Vec::new();
        for a in apps {
            if self.apps.get(&a.pid).map(|x| x.is_hidden) != Some(a.is_hidden) {
                hidden_changed.push((a.pid, a.is_hidden));
            }
            self.apps.insert(a.pid, a);
        }
        let ids: BTreeSet<WindowId> = windows.iter().map(|w| w.id).collect();
        for id in self.windows.keys().copied().collect::<Vec<_>>() {
            if !ids.contains(&id) {
                self.remove_window(id);
            }
        }
        for info in windows {
            if self.windows.contains_key(&info.id) {
                let id = info.id;
                if let Some(w) = self.windows.get_mut(&id) {
                    w.info = info;
                }
                self.sync_window_state(id);
            } else {
                self.register_window(info, q);
            }
        }
        for (pid, hidden) in hidden_changed {
            self.set_app_hidden(pid, hidden);
        }
        self.native_focus = focused_window;
        self.native_focus_dirty = true;
        if focused_app.is_some() {
            self.active_app = focused_app;
        }
    }

    /// The first snapshot: discover everything, restore workspace memory, apply the monitor
    /// setup and presets, run `after-startup-command`.
    fn startup(
        &mut self,
        monitors: Vec<MonitorInfo>,
        apps: Vec<AppInfo>,
        windows: Vec<WindowInfo>,
        focused_window: Option<WindowId>,
        focused_app: Option<Pid>,
        q: &dyn PlatformQuery,
    ) {
        self.started = true;
        self.startup_session = true;
        self.set_monitor_infos(monitors);
        self.rearrange_workspaces_on_monitors();
        self.ensure_visible_workspaces();
        for a in apps {
            self.apps.insert(a.pid, a);
        }
        self.active_app = focused_app;
        self.notice(Notice::PlacementLog(format!(
            "restore for windoz {}",
            self.version
        )));

        // Where each window goes: remembered workspace, else the visible workspace of the
        // monitor it's on (AeroSpace startup behaviour).
        let managed: Vec<WindowInfo> = windows
            .iter()
            .filter(|w| w.kind != WindowKind::Popup)
            .cloned()
            .collect();
        let plan = if self.config.restore_workspaces_on_startup {
            self.plan_restore(&managed)
        } else {
            Default::default()
        };
        for info in windows {
            let id = info.id;
            let kind = info.kind;
            let mut win = Win::new(info);
            if kind == WindowKind::Popup {
                win.place = Place::Popup;
                self.windows.insert(id, win);
                continue;
            }
            win.place = Place::Tree;
            self.windows.insert(id, win);
        }
        self.restore_trees(&plan);
        for info in &managed {
            let id = info.id;
            if self
                .windows
                .get(&id)
                .and_then(|w| w.workspace.as_ref())
                .is_some()
            {
                continue; // placed by a restored tree
            }
            let m = self.monitor_approx(info.frame.center());
            let default_ws = self.active_workspace_of(m);
            let target = match plan.targets.get(&id) {
                Some(t) => t.clone(),
                None => default_ws.clone(),
            };
            if target != default_ws {
                let app = self.app_key(info.pid);
                self.notice(Notice::PlacementLog(format!(
                    "{app} ({id}): {default_ws} -> {target}"
                )));
            }
            self.attach_window(id, &target, info.kind == WindowKind::Dialog);
        }
        let ids: Vec<WindowId> = managed.iter().map(|w| w.id).collect();
        for id in &ids {
            self.sync_window_state(*id);
        }
        for id in &ids {
            let mut io = Io::default();
            self.run_on_window_detected(*id, &mut io, q);
        }

        self.native_focus = focused_window;
        self.native_focus_dirty = false;
        let focused = focused_window.filter(|w| self.window_visual_workspace(*w).is_some());
        match focused {
            Some(w) => {
                self.focus_window(w);
            }
            None => {
                let ws = self.active_workspace_of(self.main_monitor_index());
                self.focus_workspace(&ws);
            }
        }
        if self.config.remember_monitor_setups {
            let id = self.setup_id();
            // Started in another setup than last time (e.g. after a reboot at home): windows go
            // where they were in this one. Same setup: the restore above already placed them.
            let move_windows = self.config.restore_workspaces_on_startup
                && self.memory.active_setup.as_deref() != Some(id.as_str());
            self.apply_monitor_setup(&id, move_windows);
            if let Some(w) = focused {
                self.focus_window(w);
            }
        }
        self.reapply_all_presets();
        self.startup_session = false;
        let live = self.live_focus();
        self.last_known_focus = self.freeze(&live);
        self.memory.restored = true;
        let cmds = self.config.after_startup_command.clone();
        let mut io = Io::default();
        self.run_commands(&cmds, &crate::commands::Env::default(), &mut io, q);
    }
}
