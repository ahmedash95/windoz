//! Workspaces: creation on demand, garbage collection, monitor assignment (force assignment,
//! last assigned monitor) and the visible-workspace-per-monitor map.
//!
//! Ported from AeroSpace (MIT), Sources/AppBundle/tree/Workspace.swift (getStubWorkspace,
//! setActiveWorkspace, rearrangeWorkspacesOnMonitors, garbageCollectUnusedWorkspaces).

use std::collections::BTreeMap;

use windoz_config::resolve_orientation;
use windoz_tree::WorkspaceTree;

use crate::model::{compare_workspace_names, Place, PointKey, Ws};
use crate::state::State;

impl State {
    /// Get or create a workspace (AeroSpace `Workspace.get(byName:)`).
    pub fn ensure_ws(&mut self, name: &str) {
        if self.workspaces.contains_key(name) {
            return;
        }
        let monitor = self.workspace_monitor(name);
        let m = &self.monitors[monitor];
        let orientation = resolve_orientation(
            &self.config.default_root_container_orientation,
            m.info.frame.width,
            m.info.frame.height,
        );
        let tree = WorkspaceTree::new(self.config.default_root_container_layout, orientation);
        self.workspaces.insert(
            name.to_string(),
            Ws {
                tree,
                assigned: None,
            },
        );
    }

    /// Workspace names in AeroSpace order.
    pub fn sorted_workspace_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.workspaces.keys().cloned().collect();
        v.sort_by(|a, b| compare_workspace_names(a, b));
        v
    }

    /// Windows attached to a workspace but outside its tree (hidden-app, native fullscreen,
    /// ghost).
    pub fn special_windows_of(&self, ws: &str) -> Vec<u32> {
        self.windows
            .values()
            .filter(|w| {
                w.workspace.as_deref() == Some(ws)
                    && matches!(
                        w.place,
                        Place::HiddenApp | Place::NativeFullscreen | Place::Ghost
                    )
            })
            .map(|w| w.id())
            .collect()
    }

    /// AeroSpace `isEffectivelyEmpty`.
    pub fn ws_is_empty(&self, name: &str) -> bool {
        match self.workspaces.get(name) {
            None => true,
            Some(ws) => ws.tree.is_empty() && self.special_windows_of(name).is_empty(),
        }
    }

    pub fn is_persistent(&self, name: &str) -> bool {
        self.config.persistent_workspaces.iter().any(|p| p == name)
    }

    pub fn ws_visible_point(&self, name: &str) -> Option<PointKey> {
        self.visible
            .iter()
            .find(|(_, w)| w.as_str() == name)
            .map(|(k, _)| *k)
    }

    pub fn is_ws_visible(&self, name: &str) -> bool {
        self.ws_visible_point(name).is_some()
    }

    /// Index of the monitor a force-assigned workspace must live on.
    pub fn force_assigned_monitor(&self, name: &str) -> Option<usize> {
        let pats = self
            .config
            .workspace_to_monitor_force_assignment
            .get(name)?;
        self.resolve_monitor_patterns(pats)
    }

    /// AeroSpace `workspaceMonitor`: forced ?? visible ?? assigned ?? main.
    pub fn workspace_monitor(&self, name: &str) -> usize {
        if let Some(i) = self.force_assigned_monitor(name) {
            return i;
        }
        if let Some(k) = self.ws_visible_point(name) {
            return self.monitor_approx_key(k);
        }
        if let Some(k) = self.workspaces.get(name).and_then(|w| w.assigned) {
            return self.monitor_approx_key(k);
        }
        self.main_monitor_index()
    }

    fn is_valid_assignment(&self, name: &str, point: PointKey) -> bool {
        match self.force_assigned_monitor(name) {
            Some(i) => self.monitors[i].key() == point,
            None => true,
        }
    }

    /// Make `name` the visible workspace of the monitor at `point`. Returns false when force
    /// assignment forbids it. The monitor `name` was visible on (if another one) is left without
    /// a visible workspace; call `ensure_visible_workspaces` afterwards.
    pub fn set_active_workspace(&mut self, point: PointKey, name: &str) -> bool {
        if !self.is_valid_assignment(name, point) {
            return false;
        }
        self.ensure_ws(name);
        if let Some(prev_point) = self.ws_visible_point(name) {
            if let Some(w) = self.visible.remove(&prev_point) {
                self.prev_visible.insert(prev_point, w);
            }
        }
        if let Some(prev_ws) = self.visible.remove(&point) {
            self.prev_visible.insert(point, prev_ws);
        }
        self.visible.insert(point, name.to_string());
        if let Some(ws) = self.workspaces.get_mut(name) {
            ws.assigned = Some(point);
        }
        true
    }

    /// The visible workspace of a monitor (creating a stub one when needed).
    pub fn active_workspace_of(&mut self, monitor: usize) -> String {
        let point = self.monitors[monitor].key();
        if let Some(w) = self.visible.get(&point) {
            return w.clone();
        }
        let stub = self.stub_workspace_for(point);
        if !self.set_active_workspace(point, &stub) {
            tracing::error!(workspace = %stub, "stub workspace is incompatible with its monitor");
        }
        stub
    }

    /// Visible workspace of a monitor without creating anything.
    pub fn visible_ws_of(&self, monitor: usize) -> Option<String> {
        self.visible.get(&self.monitors[monitor].key()).cloned()
    }

    /// An invisible workspace that belongs to the monitor at `point` (AeroSpace
    /// `getStubWorkspace(forPoint:)`).
    pub fn stub_workspace_for(&mut self, point: PointKey) -> String {
        let monitor = self.monitor_index_by_key(point);
        if let Some(prev) = self.prev_visible.get(&point).cloned() {
            if self.workspaces.contains_key(&prev)
                && !self.is_ws_visible(&prev)
                && monitor == Some(self.workspace_monitor(&prev))
                && self.force_assigned_monitor(&prev).is_none()
            {
                return prev;
            }
        }
        for name in self.sorted_workspace_names() {
            if !self.is_ws_visible(&name) && Some(self.workspace_monitor(&name)) == monitor {
                return name;
            }
        }
        let mut i: u64 = 1;
        loop {
            let name = i.to_string();
            if self.ws_is_empty(&name)
                && !self.is_ws_visible(&name)
                && !self.is_persistent(&name)
                && self.force_assigned_monitor(&name).is_none()
            {
                self.ensure_ws(&name);
                return name;
            }
            i += 1;
        }
    }

    /// Every monitor shows exactly one workspace.
    pub fn ensure_visible_workspaces(&mut self) {
        // Drop entries for monitors that no longer exist.
        let points = self.monitor_points();
        if self.visible.keys().any(|k| !points.contains(k)) {
            self.rearrange_workspaces_on_monitors();
            return;
        }
        for i in 0..self.monitors.len() {
            let _ = self.active_workspace_of(i);
        }
    }

    /// Re-map visible workspaces after the monitor set changed: each new monitor keeps the
    /// workspace of the nearest old monitor. Ported from AeroSpace (MIT),
    /// `rearrangeWorkspacesOnMonitors`.
    pub fn rearrange_workspaces_on_monitors(&mut self) {
        let new_screens = self.monitor_points();
        let dist = |a: PointKey, b: PointKey| -> f64 {
            let dx = (a.0 - b.0) as f64;
            let dy = (a.1 - b.1) as f64;
            (dx * dx + dy * dy).sqrt()
        };
        let mut new_to_old: BTreeMap<PointKey, PointKey> = BTreeMap::new();
        for old in self.visible.keys().copied() {
            let Some(new) = new_screens.iter().copied().min_by(|a, b| {
                dist(*a, old)
                    .partial_cmp(&dist(*b, old))
                    .unwrap_or(std::cmp::Ordering::Equal)
            }) else {
                continue;
            };
            if let Some(prev_old) = new_to_old.get(&new) {
                if dist(*prev_old, new) <= dist(old, new) {
                    continue;
                }
            }
            new_to_old.insert(new, old);
        }
        let old_visible = std::mem::take(&mut self.visible);
        for new in new_screens {
            if let Some(ws) = new_to_old
                .get(&new)
                .and_then(|old| old_visible.get(old))
                .cloned()
            {
                if self.set_active_workspace(new, &ws) {
                    continue;
                }
            }
            let stub = self.stub_workspace_for(new);
            if !self.set_active_workspace(new, &stub) {
                tracing::error!(workspace = %stub, "stub workspace is incompatible with its monitor");
            }
        }
    }

    pub fn ensure_persistent_workspaces(&mut self) {
        let names = self.config.persistent_workspaces.clone();
        for n in names {
            self.ensure_ws(&n);
        }
    }

    /// Remove empty, invisible, non-persistent, unfocused workspaces.
    pub fn gc_workspaces(&mut self) {
        self.ensure_persistent_workspaces();
        let focused = self.focus.workspace.clone();
        let names: Vec<String> = self.workspaces.keys().cloned().collect();
        for n in names {
            if n == focused || self.is_persistent(&n) || self.is_ws_visible(&n) {
                continue;
            }
            if self.ws_is_empty(&n) {
                self.workspaces.remove(&n);
            }
        }
    }

    /// After monitor or arrangement changes: the focused workspace must be shown.
    pub fn keep_focused_workspace_visible(&mut self) {
        let fws = self.focus.workspace.clone();
        if self.workspaces.contains_key(&fws) && !self.is_ws_visible(&fws) {
            let m = self.workspace_monitor(&fws);
            let point = self.monitors[m].key();
            self.set_active_workspace(point, &fws);
            self.ensure_visible_workspaces();
        }
        let live = self.live_focus();
        let m = self.workspace_monitor(&live.workspace);
        self.focus.monitor = self.monitors[m].id;
    }

    /// Visible workspaces in monitor order.
    pub fn visible_workspaces(&self) -> Vec<String> {
        self.monitors
            .iter()
            .filter_map(|m| self.visible.get(&m.key()).cloned())
            .collect()
    }
}
