//! Layout presets (phase 6, replaces `cycle-layout.sh`): `layout-preset <name>|--cycle|--forget`,
//! remembered per workspace and per monitor setup with a global per-workspace fallback, and
//! re-applied on new windows, at startup and when the monitor setup changes.

use windoz_command::LayoutPresetArg;
use windoz_config::PresetKind;
use windoz_tree::{ContainerTarget, MasterStackOpts};
use windoz_types::{ContainerLayout, Orientation, WindowId};

use crate::commands::{Env, Io, FAIL, SUCC};
use crate::state::State;

use windoz_config::LayoutPreset;

impl State {
    fn preset_names(&self) -> Vec<String> {
        let list = if self.config.layout_presets.is_empty() {
            LayoutPreset::builtins()
        } else {
            self.config.layout_presets.clone()
        };
        list.into_iter().map(|p| p.name).collect()
    }

    fn preset_kind(&self, name: &str) -> Option<PresetKind> {
        self.config
            .layout_preset(name)
            .or_else(|| self.config.layout_presets.iter().find(|p| p.name == name))
            .map(|p| p.kind.clone())
            .or_else(|| {
                LayoutPreset::builtins()
                    .into_iter()
                    .find(|p| p.name == name)
                    .map(|p| p.kind)
            })
    }

    /// Remembered preset of a workspace: this monitor setup's, else the last one picked anywhere.
    pub fn remembered_preset(&self, ws: &str) -> Option<String> {
        let setup = self.setup_id();
        self.memory
            .presets
            .get(&setup)
            .and_then(|m| m.get(ws))
            .or_else(|| self.memory.global_presets.get(ws))
            .cloned()
    }

    fn remember_preset(&mut self, ws: &str, name: &str) {
        let setup = self.setup_id();
        self.memory
            .presets
            .entry(setup)
            .or_default()
            .insert(ws.to_string(), name.to_string());
        self.memory
            .global_presets
            .insert(ws.to_string(), name.to_string());
    }

    /// Stop re-applying a preset to `ws` (manual tree commands, `layout-preset --forget`).
    pub fn forget_preset(&mut self, ws: &str) {
        let setup = self.setup_id();
        if let Some(m) = self.memory.presets.get_mut(&setup) {
            m.remove(ws);
        }
        self.memory.global_presets.remove(ws);
        self.memory.main_windows.remove(ws);
    }

    /// Lay a workspace out as a preset. `main` is the master-stack main window (falls back to the
    /// first tiling window).
    pub fn apply_preset(&mut self, ws: &str, name: &str, main: Option<WindowId>) -> bool {
        let Some(kind) = self.preset_kind(name) else {
            return false;
        };
        self.ensure_ws(ws);
        let mut chosen_main = None;
        if let Some(wsr) = self.workspaces.get_mut(ws) {
            let tree = &mut wsr.tree;
            tree.flatten();
            match kind {
                PresetKind::Fullscreen => {
                    tree.set_container_layout(
                        ContainerTarget::Root,
                        Some(ContainerLayout::Accordion),
                        Some(Orientation::Horizontal),
                    );
                }
                PresetKind::Column => {
                    tree.set_container_layout(
                        ContainerTarget::Root,
                        Some(ContainerLayout::Tiles),
                        Some(Orientation::Horizontal),
                    );
                    tree.balance();
                }
                PresetKind::Rows => {
                    tree.set_container_layout(
                        ContainerTarget::Root,
                        Some(ContainerLayout::Tiles),
                        Some(Orientation::Vertical),
                    );
                    tree.balance();
                }
                PresetKind::MasterStack {
                    main_ratio,
                    keep_main_size_when_alone,
                } => {
                    tree.set_master_stack_opts(MasterStackOpts {
                        main_ratio,
                        keep_main_size_when_alone,
                    });
                    tree.set_container_layout(
                        ContainerTarget::Root,
                        Some(ContainerLayout::MasterStack),
                        Some(Orientation::Horizontal),
                    );
                    tree.balance();
                    let tiling = tree.tiling_windows();
                    let m = main
                        .filter(|m| tiling.contains(m))
                        .or_else(|| tiling.first().copied());
                    if let Some(m) = m {
                        tree.make_first_in_parent(m);
                        chosen_main = Some(m);
                    }
                }
            }
        }
        if let Some(m) = chosen_main {
            self.memory.main_windows.insert(ws.to_string(), m);
        }
        true
    }

    /// Re-apply the remembered preset (new window, startup, setup change).
    pub fn reapply_remembered_preset(&mut self, ws: &str) {
        if !self.config.remember_layout_presets {
            return;
        }
        let Some(name) = self.remembered_preset(ws) else {
            return;
        };
        let main = self.memory.main_windows.get(ws).copied();
        self.apply_preset(ws, &name, main);
    }

    pub fn reapply_all_presets(&mut self) {
        if !self.config.remember_layout_presets {
            return;
        }
        let names: Vec<String> = self
            .workspaces
            .iter()
            .filter(|(_, w)| !w.tree.is_empty())
            .map(|(n, _)| n.clone())
            .collect();
        for n in names {
            self.reapply_remembered_preset(&n);
        }
    }

    pub(crate) fn cmd_layout_preset(
        &mut self,
        arg: &LayoutPresetArg,
        workspace: Option<&str>,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(None, workspace, env, io) else {
            return FAIL;
        };
        let ws = focus.workspace.clone();
        let main = focus.window.filter(|w| {
            self.workspaces
                .get(&ws)
                .map(|x| x.tree.contains(*w) && !x.tree.is_floating(*w))
                .unwrap_or(false)
        });
        let name = match arg {
            LayoutPresetArg::Forget => {
                self.forget_preset(&ws);
                return SUCC;
            }
            LayoutPresetArg::Name(n) => {
                if self.preset_kind(n).is_none() {
                    return io.fail(format!(
                        "Unknown layout preset '{n}'. Available presets: {}",
                        self.preset_names().join(", ")
                    ));
                }
                n.clone()
            }
            LayoutPresetArg::Cycle => {
                let names = self.preset_names();
                let Some(first) = names.first().cloned() else {
                    return io.fail("No layout presets configured");
                };
                let current = self.remembered_preset(&ws);
                match current.and_then(|c| names.iter().position(|n| *n == c)) {
                    Some(i) => names[(i + 1) % names.len()].clone(),
                    None => first,
                }
            }
        };
        self.apply_preset(&ws, &name, main);
        self.remember_preset(&ws, &name);
        SUCC
    }
}
