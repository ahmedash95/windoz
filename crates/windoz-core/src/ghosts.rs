//! Ghost windows (phase 6, replaces `hide-ghost-windows.sh`, config `ignore-offscreen-windows`):
//! windows macOS isn't drawing (inactive native tabs, windows on another Space) leave the tiling
//! tree while their workspace is visible, and come back to the same spot once drawn again.

use windoz_types::WindowId;

use crate::model::Place;
use crate::state::State;

impl State {
    pub fn reconcile_ghosts(&mut self) {
        let enabled = self.config.ignore_offscreen_windows;
        let mut to_ghost: Vec<WindowId> = Vec::new();
        let mut to_return: Vec<WindowId> = Vec::new();
        for w in self.windows.values() {
            match w.place {
                Place::Ghost => {
                    if !enabled || w.info.is_on_screen {
                        to_return.push(w.id());
                    }
                }
                Place::Tree if enabled => {
                    let visible = w
                        .workspace
                        .as_deref()
                        .map(|ws| self.is_ws_visible(ws))
                        .unwrap_or(false);
                    if !w.info.is_on_screen
                        && visible
                        && w.hidden_pos.is_none()
                        && self.native_focus != Some(w.id())
                        && !w.info.is_minimized
                    {
                        to_ghost.push(w.id());
                    }
                }
                _ => {}
            }
        }
        // Return in reverse id order is irrelevant: anchors reference windows still in the tree.
        for id in to_return {
            self.exit_special(id);
        }
        for id in to_ghost {
            self.enter_special(id, Place::Ghost);
        }
    }
}
