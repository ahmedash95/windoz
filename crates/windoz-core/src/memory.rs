//! Workspace memory (phase 6, replaces `workspace-memory.sh`): persisted window → workspace
//! placement and full workspace trees, restore at startup, monitor-setup arrangements, and
//! app workspace memory for new windows. All of it is serialized into one JSON document that
//! the app writes to `~/.local/state/windoz/state.json` (`Notice::PersistState`).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use windoz_tree::{InsertPosition, SnapshotNode, TreeSnapshot, WorkspaceTree};
use windoz_types::{WindowId, WindowInfo};

use crate::model::Place;
use crate::state::State;
use crate::Notice;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PersistedWindow {
    pub id: WindowId,
    /// Bundle id (or app name when there's none).
    pub app: String,
    pub title: String,
    pub workspace: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PersistedSetup {
    /// workspace → monitor key (`name#n`)
    pub monitors: BTreeMap<String, String>,
    /// Workspaces that were visible.
    pub visible: Vec<String>,
    /// Where each window (and each closed app) was in this setup. Windows go back there when the
    /// setup is connected again.
    pub windows: Vec<PersistedWindow>,
    /// Workspace trees (window order, nesting, weights) in this setup.
    pub trees: BTreeMap<String, TreeSnapshot>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Persisted {
    pub version: u32,
    pub windows: Vec<PersistedWindow>,
    pub trees: BTreeMap<String, TreeSnapshot>,
    pub setups: BTreeMap<String, PersistedSetup>,
    pub active_setup: Option<String>,
    /// setup → workspace → preset name
    pub presets: BTreeMap<String, BTreeMap<String, String>>,
    /// workspace → last preset picked in any setup (fallback)
    pub global_presets: BTreeMap<String, String>,
    /// workspace → main window of the master-stack preset
    pub main_windows: BTreeMap<String, WindowId>,
}

pub(crate) const PERSIST_VERSION: u32 = 1;

#[derive(Debug, Clone, Default)]
pub(crate) struct Memory {
    pub windows: Vec<PersistedWindow>,
    /// Trees from the previous run (consumed by the startup restore).
    pub startup_trees: BTreeMap<String, TreeSnapshot>,
    pub setups: BTreeMap<String, PersistedSetup>,
    pub active_setup: Option<String>,
    pub presets: BTreeMap<String, BTreeMap<String, String>>,
    pub global_presets: BTreeMap<String, String>,
    pub main_windows: BTreeMap<String, WindowId>,
    /// Startup restore done; saving and app placement are active.
    pub restored: bool,
}

impl Memory {
    pub fn from_persisted(src: Option<&str>) -> Memory {
        let Some(src) = src else {
            return Memory::default();
        };
        match serde_json::from_str::<Persisted>(src) {
            Ok(p) => Memory {
                windows: p.windows,
                startup_trees: p.trees,
                setups: p.setups,
                active_setup: p.active_setup,
                presets: p.presets,
                global_presets: p.global_presets,
                main_windows: p.main_windows,
                restored: false,
            },
            Err(e) => {
                tracing::warn!(error = %e, "ignoring unreadable persisted state");
                Memory::default()
            }
        }
    }
}

/// Result of matching live windows against the persisted ones.
#[derive(Debug, Clone, Default)]
pub(crate) struct RestorePlan {
    /// live window → workspace
    pub targets: HashMap<WindowId, String>,
    /// persisted window id → live window id (exact or app+title matches)
    pub id_map: HashMap<WindowId, WindowId>,
}

fn remap_node(
    n: &SnapshotNode,
    map: &HashMap<WindowId, WindowId>,
    next_dead: &mut WindowId,
) -> SnapshotNode {
    match n {
        SnapshotNode::Window { id, weight } => {
            let id = match map.get(id) {
                Some(new) => *new,
                None => {
                    *next_dead -= 1;
                    *next_dead
                }
            };
            SnapshotNode::Window {
                id,
                weight: *weight,
            }
        }
        SnapshotNode::Container {
            layout,
            orientation,
            weight,
            children,
        } => SnapshotNode::Container {
            layout: *layout,
            orientation: *orientation,
            weight: *weight,
            children: children
                .iter()
                .map(|c| remap_node(c, map, next_dead))
                .collect(),
        },
    }
}

/// Rewrite persisted window ids to live ids; unmatched ids become unique ids that can't collide
/// with live ones (counting down from `u32::MAX`).
fn remap_snapshot(s: &TreeSnapshot, map: &HashMap<WindowId, WindowId>) -> TreeSnapshot {
    let mut next_dead = WindowId::MAX;
    let root = remap_node(&s.root, map, &mut next_dead);
    let floating = s
        .floating
        .iter()
        .map(|(id, r)| {
            let id = match map.get(id) {
                Some(n) => *n,
                None => {
                    next_dead -= 1;
                    next_dead
                }
            };
            (id, *r)
        })
        .collect();
    let fullscreen = s
        .fullscreen
        .and_then(|(id, nog)| map.get(&id).map(|n| (*n, nog)));
    TreeSnapshot {
        root,
        floating,
        fullscreen,
    }
}

impl State {
    fn memory_enabled(&self) -> bool {
        self.config.restore_workspaces_on_startup
            || self.config.remember_monitor_setups
            || self.config.remember_layout_presets
            || self.config.app_workspace_memory.enabled
    }

    /// Match live windows to persisted ones: same id + app, then same app + title, then the
    /// app's first remembered workspace (`workspace-memory.sh restore`).
    pub fn plan_restore(&self, live: &[WindowInfo]) -> RestorePlan {
        self.plan_placement(&self.memory.windows, live, true)
    }

    /// `by_app`: also send windows that match nothing to the app's remembered workspace.
    fn plan_placement(
        &self,
        entries: &[PersistedWindow],
        live: &[WindowInfo],
        by_app: bool,
    ) -> RestorePlan {
        let mut used = vec![false; entries.len()];
        let mut plan = RestorePlan::default();
        let apps: HashMap<WindowId, String> =
            live.iter().map(|w| (w.id, self.app_key(w.pid))).collect();
        for w in live {
            let app = &apps[&w.id];
            if let Some(i) = entries.iter().position(|e| e.id == w.id && &e.app == app) {
                used[i] = true;
                plan.targets.insert(w.id, entries[i].workspace.clone());
                plan.id_map.insert(entries[i].id, w.id);
            }
        }
        for w in live {
            if plan.targets.contains_key(&w.id) {
                continue;
            }
            let app = &apps[&w.id];
            if let Some(i) = (0..entries.len())
                .find(|&i| !used[i] && &entries[i].app == app && entries[i].title == w.title)
            {
                used[i] = true;
                plan.targets.insert(w.id, entries[i].workspace.clone());
                plan.id_map.entry(entries[i].id).or_insert(w.id);
            }
        }
        for w in live {
            if !by_app || plan.targets.contains_key(&w.id) {
                continue;
            }
            let app = &apps[&w.id];
            if let Some(e) = entries.iter().find(|e| &e.app == app) {
                plan.targets.insert(w.id, e.workspace.clone());
            }
        }
        plan
    }

    /// Rebuild remembered workspace trees (window order, nesting, weights) for windows that
    /// were matched by id or by app + title.
    pub fn restore_trees(&mut self, plan: &RestorePlan) {
        let trees = std::mem::take(&mut self.memory.startup_trees);
        if !self.config.restore_workspaces_on_startup {
            return;
        }
        for (ws, snap) in trees {
            let kept: HashSet<WindowId> = plan
                .id_map
                .values()
                .copied()
                .filter(|new| plan.targets.get(new) == Some(&ws) && self.windows.contains_key(new))
                .collect();
            if kept.is_empty() {
                continue;
            }
            let remapped = remap_snapshot(&snap, &plan.id_map);
            let tree = WorkspaceTree::from_snapshot(&remapped, &|id| kept.contains(&id));
            if tree.is_empty() {
                continue;
            }
            self.ensure_ws(&ws);
            let ids = tree.all_windows();
            let floating: HashSet<WindowId> = tree.floating_windows().into_iter().collect();
            if let Some(wsr) = self.workspaces.get_mut(&ws) {
                wsr.tree = tree;
            }
            for id in ids {
                let (pid, center) = match self.windows.get(&id) {
                    Some(w) => (w.info.pid, w.info.frame.center()),
                    None => continue,
                };
                let default_ws = {
                    let m = self.monitor_approx(center);
                    self.active_workspace_of(m)
                };
                if default_ws != ws {
                    let app = self.app_key(pid);
                    self.notice(Notice::PlacementLog(format!(
                        "{app} ({id}): {default_ws} -> {ws}"
                    )));
                }
                if let Some(w) = self.windows.get_mut(&id) {
                    w.workspace = Some(ws.clone());
                    w.last_workspace = Some(ws.clone());
                    w.place = Place::Tree;
                    if floating.contains(&id) {
                        w.last_applied = None;
                    }
                }
            }
        }
    }

    /// App workspace memory for a new window (`workspace-memory.sh place`). `ws` is where the
    /// window was put initially; user `on-window-detected` rules ran before and win.
    pub fn place_by_app_memory(&mut self, id: WindowId, ws: &str) {
        if !self.config.app_workspace_memory.enabled || !self.memory.restored {
            return;
        }
        let Some(win) = self.windows.get(&id) else {
            return;
        };
        if win.place != Place::Tree || win.workspace.as_deref() != Some(ws) {
            return;
        }
        if self
            .workspaces
            .get(ws)
            .map(|x| x.tree.is_floating(id))
            .unwrap_or(true)
        {
            return; // dialogs and floating windows stay where macOS put them
        }
        let pid = win.info.pid;
        let bundle = self.apps.get(&pid).and_then(|a| a.bundle_id.clone());
        if let Some(b) = &bundle {
            if self
                .config
                .app_workspace_memory
                .roaming_apps
                .iter()
                .any(|r| r == b)
            {
                return;
            }
        }
        let app = self.app_key(pid);
        let open: Vec<String> = self
            .windows
            .values()
            .filter(|w| w.id() != id && w.is_managed() && self.app_key(w.info.pid) == app)
            .filter_map(|w| self.window_visual_workspace(w.id()))
            .collect();
        let target = if !open.is_empty() {
            let distinct: HashSet<&String> = open.iter().collect();
            if distinct.contains(&ws.to_string()) {
                ws.to_string()
            } else if distinct.len() == 1 {
                open[0].clone()
            } else {
                ws.to_string()
            }
        } else {
            let mut counts: Vec<(String, usize)> = Vec::new();
            // Where the app was in this monitor setup, else anywhere.
            let in_setup = self
                .memory
                .active_setup
                .as_ref()
                .and_then(|s| self.memory.setups.get(s))
                .map(|s| s.windows.as_slice())
                .filter(|ws| ws.iter().any(|e| e.app == app && e.id != id));
            let entries = in_setup.unwrap_or(&self.memory.windows);
            for e in entries.iter().filter(|e| e.app == app && e.id != id) {
                match counts.iter_mut().find(|(w, _)| *w == e.workspace) {
                    Some((_, c)) => *c += 1,
                    None => counts.push((e.workspace.clone(), 1)),
                }
            }
            let mut best = ws.to_string();
            let mut best_count = counts
                .iter()
                .find(|(w, _)| w == ws)
                .map(|(_, c)| *c)
                .unwrap_or(0);
            for (w, c) in counts {
                if c > best_count {
                    best = w;
                    best_count = c;
                }
            }
            best
        };
        if target == ws {
            return;
        }
        let focused_app = self
            .focused_window()
            .and_then(|w| self.windows.get(&w))
            .map(|w| w.info.pid);
        let follow = focused_app == Some(pid)
            || self.active_app == Some(pid)
            || self.native_focus == Some(id);
        self.place_window_on_workspace(id, &target, InsertPosition::AppendToRoot);
        self.notice(Notice::PlacementLog(format!(
            "new window {app} ({id}): {ws} -> {target}"
        )));
        if follow {
            self.focus_window(id);
        }
    }

    /// Re-arrange workspaces for a monitor setup (`workspace-memory.sh apply_setup`): with
    /// `move_windows`, windows first go back to the workspaces they had in that setup, then
    /// workspaces go back to their monitors. A setup seen for the first time keeps the current
    /// arrangement and is remembered from now on.
    pub fn apply_monitor_setup(&mut self, id: &str, move_windows: bool) {
        match self.memory.setups.get(id).cloned() {
            Some(setup) => {
                let window_moves = if move_windows {
                    self.apply_setup_windows(&setup)
                } else {
                    0
                };
                let keys = self.monitor_setup_keys();
                let monitor_of = |k: &str| keys.iter().position(|x| x == k);
                let mut moves = 0;
                for (ws, mkey) in &setup.monitors {
                    if setup.visible.contains(ws) {
                        continue;
                    }
                    let Some(m) = monitor_of(mkey) else { continue };
                    if self.force_assigned_monitor(ws).is_some() {
                        continue;
                    }
                    if self.workspace_monitor(ws) == m {
                        continue;
                    }
                    self.ensure_ws(ws);
                    let point = self.monitors[m].key();
                    if self.is_ws_visible(ws) {
                        self.set_active_workspace(point, ws);
                    } else if let Some(w) = self.workspaces.get_mut(ws) {
                        w.assigned = Some(point);
                    }
                    moves += 1;
                }
                for ws in &setup.visible {
                    let Some(m) = setup.monitors.get(ws).and_then(|k| monitor_of(k)) else {
                        continue;
                    };
                    let point = self.monitors[m].key();
                    if self.visible.get(&point) == Some(ws) {
                        continue;
                    }
                    if self.set_active_workspace(point, ws) {
                        moves += 1;
                    }
                }
                self.ensure_visible_workspaces();
                // The focused workspace stays visible (the script re-focuses it too).
                self.keep_focused_workspace_visible();
                self.notice(Notice::PlacementLog(format!(
                    "setup {id}: {window_moves} window moves, {moves} workspace moves"
                )));
            }
            None => {
                self.notice(Notice::PlacementLog(format!(
                    "setup {id}: first time seen, remembering it from now on"
                )));
            }
        }
        self.memory.active_setup = Some(id.to_string());
    }

    /// Put windows back on the workspaces they had in `setup`, then rebuild the window order of
    /// every workspace that received windows from the setup's trees. Returns the number of
    /// windows moved.
    fn apply_setup_windows(&mut self, setup: &PersistedSetup) -> usize {
        if setup.windows.is_empty() {
            return 0;
        }
        let live: Vec<WindowInfo> = self
            .windows
            .values()
            .filter(|w| w.is_managed() && w.workspace.is_some())
            .map(|w| w.info.clone())
            .collect();
        // Window ids only change across reboots and app relaunches, so outside startup a window
        // that matches nothing was opened since and stays where it is.
        let plan = self.plan_placement(&setup.windows, &live, self.startup_session);
        let mut moved: Vec<(WindowId, String)> = plan
            .targets
            .iter()
            .filter(|(id, ws)| {
                self.windows.get(id).and_then(|w| w.workspace.as_ref()) != Some(*ws)
            })
            .map(|(id, ws)| (*id, ws.clone()))
            .collect();
        moved.sort();
        let mut gained: HashSet<String> = HashSet::new();
        for (id, target) in &moved {
            let Some(win) = self.windows.get(id) else {
                continue;
            };
            let from = win.workspace.clone().unwrap_or_default();
            let app = self.app_key(win.info.pid);
            self.place_window_on_workspace(*id, target, InsertPosition::AppendToRoot);
            self.notice(Notice::PlacementLog(format!(
                "{app} ({id}): {from} -> {target}"
            )));
            gained.insert(target.clone());
        }
        for ws in gained {
            let Some(snap) = setup.trees.get(&ws) else {
                continue;
            };
            let Some(old) = self.workspaces.get(&ws).map(|w| w.tree.clone()) else {
                continue;
            };
            let kept: HashSet<WindowId> = plan
                .id_map
                .values()
                .copied()
                .filter(|new| old.contains(*new) && plan.targets.get(new) == Some(&ws))
                .collect();
            if kept.is_empty() {
                continue;
            }
            let mut tree =
                WorkspaceTree::from_snapshot(&remap_snapshot(snap, &plan.id_map), &|id| {
                    kept.contains(&id)
                });
            for id in old.all_windows() {
                if tree.contains(id) {
                    continue;
                }
                match old.floating_frame(id) {
                    Some(frame) if old.is_floating(id) => tree.insert_floating(id, frame),
                    _ => tree.insert_tiling(id, InsertPosition::AppendToRoot),
                }
            }
            if let Some(wsr) = self.workspaces.get_mut(&ws) {
                wsr.tree = tree;
            }
        }
        moved.len()
    }

    fn record_monitor_setup(&mut self) {
        let id = self.setup_id();
        if self.memory.active_setup.as_deref() != Some(id.as_str()) {
            return;
        }
        let keys = self.monitor_setup_keys();
        let previous = self
            .memory
            .setups
            .get(&id)
            .map(|s| s.windows.clone())
            .unwrap_or_default();
        let mut setup = PersistedSetup {
            windows: self.window_entries(&previous),
            trees: self.tree_snapshots(),
            ..Default::default()
        };
        for ws in self.sorted_workspace_names() {
            let m = self.workspace_monitor(&ws);
            if let Some(k) = keys.get(m) {
                setup.monitors.insert(ws, k.clone());
            }
        }
        setup.visible = self.visible_workspaces();
        self.memory.setups.insert(id, setup);
    }

    /// Current window entries plus remembered entries of apps that have no windows now.
    fn current_window_entries(&self) -> Vec<PersistedWindow> {
        self.window_entries(&self.memory.windows)
    }

    /// Current window entries plus the entries in `remembered` of apps that have no windows now.
    fn window_entries(&self, remembered: &[PersistedWindow]) -> Vec<PersistedWindow> {
        let mut out = Vec::new();
        let mut apps_with_windows = HashSet::new();
        for w in self.windows.values() {
            if !w.is_managed() {
                continue;
            }
            let Some(ws) = w.workspace.clone().or_else(|| w.last_workspace.clone()) else {
                continue;
            };
            let app = self.app_key(w.info.pid);
            apps_with_windows.insert(app.clone());
            out.push(PersistedWindow {
                id: w.id(),
                app,
                title: w.info.title.clone(),
                workspace: ws,
            });
        }
        for e in remembered {
            if !apps_with_windows.contains(&e.app) {
                out.push(e.clone());
            }
        }
        out
    }

    fn tree_snapshots(&self) -> BTreeMap<String, TreeSnapshot> {
        self.workspaces
            .iter()
            .filter(|(_, w)| !w.tree.is_empty())
            .map(|(n, w)| (n.clone(), w.tree.to_snapshot()))
            .collect()
    }

    /// Update the in-memory state and emit `PersistState` when the document changed.
    pub fn save_memory(&mut self) {
        if !self.memory.restored || !self.memory_enabled() {
            return;
        }
        if self.config.remember_monitor_setups && !self.fallback_monitor {
            self.record_monitor_setup();
        }
        self.memory.windows = self.current_window_entries();
        let trees = self.tree_snapshots();
        let p = Persisted {
            version: PERSIST_VERSION,
            windows: self.memory.windows.clone(),
            trees,
            setups: if self.config.remember_monitor_setups {
                self.memory.setups.clone()
            } else {
                BTreeMap::new()
            },
            active_setup: self.memory.active_setup.clone(),
            presets: if self.config.remember_layout_presets {
                self.memory.presets.clone()
            } else {
                BTreeMap::new()
            },
            global_presets: if self.config.remember_layout_presets {
                self.memory.global_presets.clone()
            } else {
                BTreeMap::new()
            },
            main_windows: self.memory.main_windows.clone(),
        };
        match serde_json::to_string(&p) {
            Ok(json) => {
                if self.last_persisted.as_deref() != Some(json.as_str()) {
                    self.last_persisted = Some(json.clone());
                    self.notice(Notice::PersistState(json));
                }
            }
            Err(e) => tracing::error!(error = %e, "can't serialize state"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windoz_types::{ContainerLayout, Orientation};

    #[test]
    fn remap_rewrites_matched_ids_and_isolates_unmatched_ones() {
        let s = TreeSnapshot {
            root: SnapshotNode::Container {
                layout: ContainerLayout::Tiles,
                orientation: Orientation::Horizontal,
                weight: 1.0,
                children: vec![
                    SnapshotNode::Window { id: 1, weight: 1.0 },
                    SnapshotNode::Window { id: 2, weight: 2.0 },
                ],
            },
            floating: vec![(3, windoz_types::Rect::new(0.0, 0.0, 10.0, 10.0))],
            fullscreen: Some((1, false)),
        };
        let mut map = HashMap::new();
        map.insert(1, 100);
        let r = remap_snapshot(&s, &map);
        let SnapshotNode::Container { children, .. } = &r.root else {
            panic!("container expected")
        };
        assert_eq!(
            children[0],
            SnapshotNode::Window {
                id: 100,
                weight: 1.0
            }
        );
        assert!(
            matches!(children[1], SnapshotNode::Window { id, weight } if id > 1_000_000 && weight == 2.0)
        );
        assert!(r.floating[0].0 > 1_000_000);
        assert_eq!(r.fullscreen, Some((100, false)));
    }

    #[test]
    fn persisted_state_roundtrips_and_tolerates_missing_fields() {
        let m = Memory::from_persisted(Some(
            r#"{"version":1,"windows":[{"id":5,"app":"com.x","title":"t","workspace":"3"}]}"#,
        ));
        assert_eq!(m.windows.len(), 1);
        assert_eq!(m.windows[0].workspace, "3");
        let bad = Memory::from_persisted(Some("not json"));
        assert!(bad.windows.is_empty());
    }
}
