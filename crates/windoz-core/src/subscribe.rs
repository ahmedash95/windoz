//! `subscribe` event JSON lines, byte-compatible with AeroSpace's `ServerEvent` encoding
//! (sorted keys, absent optionals omitted, no whitespace).

use windoz_command::SubscribeEvent;
use windoz_types::WindowId;

use crate::state::State;
use crate::Notice;

/// One event; `None` fields are omitted from the JSON.
#[derive(Debug, Clone, Default)]
pub(crate) struct EventJson {
    pub event: &'static str,
    pub app_bundle_id: Option<String>,
    pub app_name: Option<String>,
    pub binding: Option<String>,
    pub mode: Option<String>,
    pub monitor_id: Option<u32>,
    pub prev_workspace: Option<String>,
    pub window_id: Option<WindowId>,
    pub workspace: Option<String>,
}

fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

impl EventJson {
    pub fn to_line(&self) -> String {
        // Keys in sorted order: _event, appBundleId, appName, binding, mode, monitorId,
        // prevWorkspace, windowId, workspace.
        let mut parts = vec![format!("\"_event\":{}", json_str(self.event))];
        if let Some(v) = &self.app_bundle_id {
            parts.push(format!("\"appBundleId\":{}", json_str(v)));
        }
        if let Some(v) = &self.app_name {
            parts.push(format!("\"appName\":{}", json_str(v)));
        }
        if let Some(v) = &self.binding {
            parts.push(format!("\"binding\":{}", json_str(v)));
        }
        if let Some(v) = &self.mode {
            parts.push(format!("\"mode\":{}", json_str(v)));
        }
        if let Some(v) = self.monitor_id {
            parts.push(format!("\"monitorId\":{v}"));
        }
        if let Some(v) = &self.prev_workspace {
            parts.push(format!("\"prevWorkspace\":{}", json_str(v)));
        }
        if let Some(v) = self.window_id {
            parts.push(format!("\"windowId\":{v}"));
        }
        if let Some(v) = &self.workspace {
            parts.push(format!("\"workspace\":{}", json_str(v)));
        }
        format!("{{{}}}", parts.join(","))
    }
}

pub(crate) fn focus_changed(window: Option<WindowId>, workspace: &str) -> EventJson {
    EventJson {
        event: "focus-changed",
        window_id: window,
        workspace: Some(workspace.to_string()),
        ..Default::default()
    }
}

pub(crate) fn focused_monitor_changed(workspace: &str, monitor_id: u32) -> EventJson {
    EventJson {
        event: "focused-monitor-changed",
        workspace: Some(workspace.to_string()),
        monitor_id: Some(monitor_id),
        ..Default::default()
    }
}

pub(crate) fn workspace_changed(workspace: &str, prev: &str) -> EventJson {
    EventJson {
        event: "focused-workspace-changed",
        workspace: Some(workspace.to_string()),
        prev_workspace: Some(prev.to_string()),
        ..Default::default()
    }
}

pub(crate) fn mode_changed(mode: Option<&str>) -> EventJson {
    EventJson {
        event: "mode-changed",
        mode: mode.map(str::to_string),
        ..Default::default()
    }
}

pub(crate) fn binding_triggered(mode: &str, binding: &str) -> EventJson {
    EventJson {
        event: "binding-triggered",
        mode: Some(mode.to_string()),
        binding: Some(binding.to_string()),
        ..Default::default()
    }
}

pub(crate) fn window_detected(
    window: WindowId,
    workspace: Option<&str>,
    app_bundle_id: Option<&str>,
    app_name: Option<&str>,
) -> EventJson {
    EventJson {
        event: "window-detected",
        window_id: Some(window),
        workspace: workspace.map(str::to_string),
        app_bundle_id: app_bundle_id.map(str::to_string),
        app_name: app_name.map(str::to_string),
        ..Default::default()
    }
}

impl State {
    pub fn broadcast(&mut self, event: SubscribeEvent, ev: EventJson) {
        self.notice(Notice::Broadcast {
            event,
            json: ev.to_line(),
        });
    }

    /// Initial lines for a new subscriber (AeroSpace `handleSubscribeAndWaitTillError`).
    pub fn subscribe_initial(&self, events: &[SubscribeEvent]) -> Vec<String> {
        let f = self.live_focus();
        let monitor = self.monitors[self.workspace_monitor(&f.workspace)].id;
        let mut out = Vec::new();
        for e in events {
            let ev = match e {
                SubscribeEvent::FocusChanged => focus_changed(f.window, &f.workspace),
                SubscribeEvent::FocusedWorkspaceChanged => {
                    workspace_changed(&f.workspace, &f.workspace)
                }
                SubscribeEvent::ModeChanged => mode_changed(self.mode.as_deref()),
                SubscribeEvent::FocusedMonitorChanged => {
                    focused_monitor_changed(&f.workspace, monitor)
                }
                SubscribeEvent::WindowDetected | SubscribeEvent::BindingTriggered => continue,
                #[allow(unreachable_patterns)]
                _ => continue,
            };
            out.push(ev.to_line());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_lines_match_aerospace() {
        assert_eq!(
            focused_monitor_changed("M", 1).to_line(),
            r#"{"_event":"focused-monitor-changed","monitorId":1,"workspace":"M"}"#
        );
        assert_eq!(
            workspace_changed("M", "M").to_line(),
            r#"{"_event":"focused-workspace-changed","prevWorkspace":"M","workspace":"M"}"#
        );
        assert_eq!(
            mode_changed(Some("main")).to_line(),
            r#"{"_event":"mode-changed","mode":"main"}"#
        );
        assert_eq!(
            focus_changed(Some(28218), "M").to_line(),
            r#"{"_event":"focus-changed","windowId":28218,"workspace":"M"}"#
        );
        assert_eq!(
            binding_triggered("main", "alt-tab").to_line(),
            r#"{"_event":"binding-triggered","binding":"alt-tab","mode":"main"}"#
        );
        assert_eq!(
            focus_changed(None, "1").to_line(),
            r#"{"_event":"focus-changed","workspace":"1"}"#
        );
        assert_eq!(
            window_detected(5, Some("2"), Some("com.x"), Some("X \"q\"")).to_line(),
            r#"{"_event":"window-detected","appBundleId":"com.x","appName":"X \"q\"","windowId":5,"workspace":"2"}"#
        );
    }
}
