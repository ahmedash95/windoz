//! `debug-windows` text dump and the debug viewer model dump.

use std::fmt::Write as _;

use windoz_types::{Rect, WindowId};

use crate::model::Place;
use crate::state::State;

fn rect_str(r: &Rect) -> String {
    format!(
        "{{x: {}, y: {}, w: {}, h: {}}}",
        r.x, r.y, r.width, r.height
    )
}

impl State {
    pub fn debug_window(&self, w: WindowId) -> Option<String> {
        let win = self.windows.get(&w)?;
        let app = self.apps.get(&win.info.pid);
        let mut s = String::new();
        let _ = writeln!(s, "window {w}");
        let _ = writeln!(s, "  title: {:?}", win.info.title);
        let _ = writeln!(
            s,
            "  app: {} (pid {}, bundle id {})",
            app.map(|a| a.name.as_str()).unwrap_or("?"),
            win.info.pid,
            app.and_then(|a| a.bundle_id.as_deref()).unwrap_or("NULL")
        );
        let _ = writeln!(s, "  kind: {:?}", win.info.kind);
        let _ = writeln!(s, "  place: {:?}", win.place);
        let _ = writeln!(s, "  layout: {}", self.window_layout_string(w));
        let _ = writeln!(
            s,
            "  workspace: {}",
            win.workspace.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            s,
            "  flags: minimized={} native_fullscreen={} on_screen={} hidden_in_corner={}",
            win.info.is_minimized,
            win.info.is_native_fullscreen,
            win.info.is_on_screen,
            win.hidden_pos.is_some()
        );
        let _ = writeln!(s, "  frame (reported): {}", rect_str(&win.info.frame));
        let _ = write!(
            s,
            "  frame (applied):  {}",
            win.last_applied
                .map(|r| rect_str(&r))
                .unwrap_or_else(|| "-".into())
        );
        Some(s)
    }

    pub fn debug_dump(&self) -> String {
        let mut s = String::new();
        let f = self.live_focus();
        let _ = writeln!(
            s,
            "enabled: {}  mode: {}  focus: {} / {}",
            self.enabled,
            self.mode.as_deref().unwrap_or("-"),
            f.workspace,
            f.window
                .map(|w| w.to_string())
                .unwrap_or_else(|| "-".into())
        );
        let _ = writeln!(s, "setup: {}", self.setup_id());
        let _ = writeln!(s, "monitors:");
        for m in &self.monitors {
            let _ = writeln!(
                s,
                "  {} {:?}{} frame {} visible {} -> {}",
                m.id,
                m.info.name,
                if m.info.is_main { " (main)" } else { "" },
                rect_str(&m.info.frame),
                rect_str(&m.info.visible_frame),
                self.visible
                    .get(&m.key())
                    .map(String::as_str)
                    .unwrap_or("-")
            );
        }
        let _ = writeln!(s, "workspaces:");
        for name in self.sorted_workspace_names() {
            let Some(ws) = self.workspaces.get(&name) else {
                continue;
            };
            if ws.tree.is_empty() && self.special_windows_of(&name).is_empty() {
                continue;
            }
            let _ = writeln!(
                s,
                "  {name}{} (monitor {})",
                if self.is_ws_visible(&name) {
                    " [visible]"
                } else {
                    ""
                },
                self.monitors[self.workspace_monitor(&name)].id
            );
            for line in ws.tree.dump_with_focus(f.window).lines() {
                let _ = writeln!(s, "    {line}");
            }
            for id in self.special_windows_of(&name) {
                let place = self
                    .windows
                    .get(&id)
                    .map(|w| w.place)
                    .unwrap_or(Place::Popup);
                let _ = writeln!(s, "    {place:?}: window {id}");
            }
        }
        let _ = writeln!(s, "windows:");
        for id in self.windows.keys() {
            if let Some(d) = self.debug_window(*id) {
                for line in d.lines() {
                    let _ = writeln!(s, "  {line}");
                }
            }
        }
        s.trim_end().to_string()
    }
}
