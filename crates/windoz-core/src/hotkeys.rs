//! Binding modes and global hotkeys.
//!
//! Every (re)registration hands out fresh `HotkeyId`s, so a stale `PlatformEvent::Hotkey` from a
//! previous registration can never trigger a binding of the new mode.

use windoz_command::SubscribeEvent;
use windoz_types::{Effect, HotkeyId, PlatformQuery};

use crate::commands::{Env, Io};
use crate::state::State;
use crate::subscribe;
use crate::Notice;

impl State {
    fn register_mode_hotkeys(&mut self, mode: Option<&str>) {
        self.hotkeys.clear();
        let mut regs = Vec::new();
        if let Some(m) = mode.and_then(|m| self.config.modes.get(m)) {
            for (i, b) in m.bindings.iter().enumerate() {
                self.hotkey_seq = self.hotkey_seq.wrapping_add(1);
                let id: HotkeyId = self.hotkey_seq;
                self.hotkeys.insert(id, (m.name.clone(), i));
                regs.push((id, b.hotkey));
            }
        }
        self.effect(Effect::RegisterHotkeys(regs));
    }

    /// AeroSpace `activateMode`. Re-registers hotkeys; fires `on-mode-changed` when the mode
    /// actually changes (unless `quiet`, used at construction where no session runs yet).
    pub fn activate_mode(&mut self, target: Option<String>, quiet: bool) {
        self.register_mode_hotkeys(target.as_deref());
        let old = self.mode.clone();
        self.mode = target.clone();
        if old != target && !quiet {
            self.broadcast(
                SubscribeEvent::ModeChanged,
                subscribe::mode_changed(target.as_deref()),
            );
            if self.config.show_mode_hud {
                if let Some(m) = &target {
                    self.notice(Notice::ModeHud(m.clone()));
                }
            }
            self.pending_mode_callbacks += 1;
        }
    }

    /// Runs `on-mode-changed` callbacks queued by `activate_mode`.
    pub fn run_pending_mode_callbacks(&mut self, q: &dyn PlatformQuery) {
        while self.pending_mode_callbacks > 0 {
            self.pending_mode_callbacks -= 1;
            let cmds = self.config.on_mode_changed.clone();
            let mut io = Io::default();
            self.run_commands(&cmds, &Env::default(), &mut io, q);
        }
    }

    /// Dispatch a hotkey press to its binding. Returns false for unknown/stale ids.
    pub fn handle_hotkey(&mut self, id: HotkeyId, q: &dyn PlatformQuery) -> bool {
        if !self.enabled {
            return false;
        }
        let Some((mode, idx)) = self.hotkeys.get(&id).cloned() else {
            return false;
        };
        if self.mode.as_deref() != Some(mode.as_str()) {
            return false;
        }
        let Some((notation, cmds)) = self
            .config
            .modes
            .get(&mode)
            .and_then(|m| m.bindings.get(idx))
            .map(|b| (b.notation.clone(), b.commands.clone()))
        else {
            return false;
        };
        self.broadcast(
            SubscribeEvent::BindingTriggered,
            subscribe::binding_triggered(&mode, &notation),
        );
        let mut io = Io::default();
        self.run_commands(&cmds, &Env::default(), &mut io, q);
        true
    }
}
