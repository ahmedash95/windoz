//! Config callbacks (`on-focus-changed`, `on-focused-monitor-changed`, `exec-on-workspace-change`,
//! `on-mode-changed`, `[[on-window-detected]]`) and the exec environment.

use std::collections::BTreeMap;

use windoz_command::SubscribeEvent;
use windoz_config::WindowDetectedCallback;
use windoz_types::{Effect, PlatformQuery, WindowId};

use crate::commands::{Env, Io};
use crate::model::LiveFocus;
use crate::monitors::regex_contains;
use crate::state::State;
use crate::subscribe;

pub(crate) const AEROSPACE_WINDOW_ID: &str = "AEROSPACE_WINDOW_ID";
pub(crate) const AEROSPACE_WORKSPACE: &str = "AEROSPACE_WORKSPACE";
pub(crate) const AEROSPACE_FOCUSED_WORKSPACE: &str = "AEROSPACE_FOCUSED_WORKSPACE";
pub(crate) const AEROSPACE_PREV_WORKSPACE: &str = "AEROSPACE_PREV_WORKSPACE";
pub(crate) const WINDOZ_WINDOW_ID: &str = "WINDOZ_WINDOW_ID";
pub(crate) const WINDOZ_WORKSPACE: &str = "WINDOZ_WORKSPACE";
pub(crate) const WINDOZ_FOCUSED_WORKSPACE: &str = "WINDOZ_FOCUSED_WORKSPACE";
pub(crate) const WINDOZ_PREV_WORKSPACE: &str = "WINDOZ_PREV_WORKSPACE";

/// Expand `${VAR}` references against `env` (unknown vars expand to "").
pub(crate) fn expand_env_refs(value: &str, env: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                let name = &after[..end];
                out.push_str(env.get(name).map(String::as_str).unwrap_or(""));
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

impl Env {
    /// AeroSpace `CmdEnv.withFocus`.
    pub fn with_focus(f: &LiveFocus) -> Env {
        match f.window {
            Some(w) => Env {
                window_id: Some(w),
                workspace: None,
            },
            None => Env {
                window_id: None,
                workspace: Some(f.workspace.clone()),
            },
        }
    }

    pub fn with_window(w: WindowId) -> Env {
        Env {
            window_id: Some(w),
            workspace: None,
        }
    }

    pub fn vars(&self) -> Vec<(String, String)> {
        let mut v = Vec::new();
        if let Some(w) = self.window_id {
            v.push((AEROSPACE_WINDOW_ID.to_string(), w.to_string()));
            v.push((WINDOZ_WINDOW_ID.to_string(), w.to_string()));
        }
        if let Some(ws) = &self.workspace {
            v.push((AEROSPACE_WORKSPACE.to_string(), ws.clone()));
            v.push((WINDOZ_WORKSPACE.to_string(), ws.clone()));
        }
        v
    }
}

impl State {
    /// Base exec environment: inherited env (per `exec.inherit-env-vars`) plus `exec.env-vars`.
    pub fn exec_base_env(&self) -> BTreeMap<String, String> {
        let inherited: BTreeMap<String, String> = self.env.iter().cloned().collect();
        let mut env = if self.config.exec.inherit_env_vars {
            inherited.clone()
        } else {
            BTreeMap::new()
        };
        for (k, v) in &self.config.exec.env_vars {
            env.insert(k.clone(), expand_env_refs(v, &inherited));
        }
        env
    }

    pub fn exec_env(&self, extra: Vec<(String, String)>) -> Vec<(String, String)> {
        let mut env = self.exec_base_env();
        for (k, v) in extra {
            env.insert(k, v);
        }
        env.into_iter().collect()
    }

    pub fn exec_script(&mut self, script: &str, env: &Env) {
        let env = self.exec_env(env.vars());
        self.effect(Effect::Exec {
            argv: vec!["/bin/bash".into(), "-c".into(), script.to_string()],
            env,
        });
    }

    pub fn fire_focus_changed(
        &mut self,
        live: &LiveFocus,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        self.broadcast(
            SubscribeEvent::FocusChanged,
            subscribe::focus_changed(live.window, &live.workspace),
        );
        let cmds = self.config.on_focus_changed.clone();
        self.run_commands(&cmds, &Env::with_focus(live), io, q)
    }

    pub fn fire_focused_monitor_changed(
        &mut self,
        live: &LiveFocus,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        let monitor = self.monitors[self.workspace_monitor(&live.workspace)].id;
        self.broadcast(
            SubscribeEvent::FocusedMonitorChanged,
            subscribe::focused_monitor_changed(&live.workspace, monitor),
        );
        let cmds = self.config.on_focused_monitor_changed.clone();
        self.run_commands(&cmds, &Env::with_focus(live), io, q)
    }

    pub fn fire_workspace_changed(&mut self, old: &str, new: &str, live: &LiveFocus) {
        self.broadcast(
            SubscribeEvent::FocusedWorkspaceChanged,
            subscribe::workspace_changed(new, old),
        );
        let argv = self.config.exec_on_workspace_change.clone();
        if argv.is_empty() {
            return;
        }
        let mut extra = vec![
            (AEROSPACE_FOCUSED_WORKSPACE.to_string(), new.to_string()),
            (AEROSPACE_PREV_WORKSPACE.to_string(), old.to_string()),
            (WINDOZ_FOCUSED_WORKSPACE.to_string(), new.to_string()),
            (WINDOZ_PREV_WORKSPACE.to_string(), old.to_string()),
        ];
        extra.extend(Env::with_focus(live).vars());
        let env = self.exec_env(extra);
        self.effect(Effect::Exec { argv, env });
    }

    fn callback_matches(&self, cb: &WindowDetectedCallback, w: WindowId) -> bool {
        let Some(win) = self.windows.get(&w) else {
            return false;
        };
        if let Some(startup) = cb.during_startup {
            if startup != self.startup_session {
                return false;
            }
        }
        if let Some(re) = &cb.window_title_regex_substring {
            if !regex_contains(&win.info.title, re).unwrap_or(false) {
                return false;
            }
        }
        let app = self.apps.get(&win.info.pid);
        if let Some(id) = &cb.app_id {
            if app.and_then(|a| a.bundle_id.as_deref()) != Some(id.as_str()) {
                return false;
            }
        }
        if let Some(re) = &cb.app_name_regex_substring {
            let name = app.map(|a| a.name.as_str()).unwrap_or("");
            if !regex_contains(name, re).unwrap_or(false) {
                return false;
            }
        }
        if let Some(ws) = &cb.workspace {
            if win.workspace.as_deref() != Some(ws.as_str()) {
                return false;
            }
        }
        true
    }

    /// Run `[[on-window-detected]]` for a window. Returns (exit code, whether a matching
    /// callback stopped further processing with `check-further-callbacks = false`).
    pub fn run_on_window_detected(
        &mut self,
        w: WindowId,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> (i32, bool) {
        let (ws, bundle, name) = match self.windows.get(&w) {
            Some(win) => {
                let app = self.apps.get(&win.info.pid);
                (
                    win.workspace.clone(),
                    app.and_then(|a| a.bundle_id.clone()),
                    app.map(|a| a.name.clone()),
                )
            }
            None => return (0, false),
        };
        self.broadcast(
            SubscribeEvent::WindowDetected,
            subscribe::window_detected(w, ws.as_deref(), bundle.as_deref(), name.as_deref()),
        );
        let callbacks = self.config.on_window_detected.clone();
        let mut code = 0;
        for cb in &callbacks {
            if !self.windows.contains_key(&w) {
                break;
            }
            if !self.callback_matches(cb, w) {
                continue;
            }
            if let Some(expr) = &cb.if_command {
                // AeroSpace 0.21.3 command matcher: matches when the expression exits 0.
                let mut sub = Io::default();
                if self.eval_expr(expr, &Env::with_window(w), &mut sub, q) != 0 {
                    continue;
                }
            }
            code = self.run_commands(&cb.run, &Env::with_window(w), io, q);
            if !cb.check_further_callbacks {
                return (code, true);
            }
        }
        (code, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_env_references() {
        let mut env = BTreeMap::new();
        env.insert("PATH".to_string(), "/usr/bin".to_string());
        assert_eq!(
            expand_env_refs("/opt/bin:${PATH}", &env),
            "/opt/bin:/usr/bin"
        );
        assert_eq!(expand_env_refs("${NOPE}x", &env), "x");
        assert_eq!(expand_env_refs("a${b", &env), "a${b");
    }
}
