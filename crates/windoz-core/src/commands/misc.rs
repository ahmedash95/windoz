//! Scripting and lifecycle commands: `config`, `enable`, `eval`, `mode`, `reload-config`,
//! `run-callback`, `trigger-binding`, `volume`.

use windoz_command::expr::{self, Expr};
use windoz_command::{CallbackName, ConfigQuery, OnOffToggle};
use windoz_types::{Effect, PlatformQuery, VolumeAction};

use super::{Env, Io, FAIL, NO_WINDOW_IS_FOCUSED, SUCC};
use crate::state::State;
use crate::Notice;

impl State {
    pub(crate) fn cmd_config(&mut self, query: &ConfigQuery, io: &mut Io) -> i32 {
        match query {
            ConfigQuery::Get { name, json, keys } => {
                match windoz_config::query(&self.config_src, name, *json, *keys) {
                    Ok(s) => {
                        if !s.is_empty() {
                            io.out(s);
                        }
                        SUCC
                    }
                    Err(e) => io.fail(e),
                }
            }
            ConfigQuery::MajorKeys => {
                for k in windoz_config::major_keys(&self.config_src) {
                    io.out(k);
                }
                SUCC
            }
            ConfigQuery::AllKeys => {
                for k in windoz_config::all_keys(&self.config_src) {
                    io.out(k);
                }
                SUCC
            }
            ConfigQuery::ConfigPath => match &self.config_path {
                Some(p) => {
                    io.out(p.display().to_string());
                    SUCC
                }
                None => {
                    io.fail("No config file is loaded. windoz uses the built-in default config")
                }
            },
        }
    }

    /// Switch window management on/off (menu bar, `enable`).
    pub(crate) fn set_enabled_state(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if enabled {
            self.activate_mode(Some("main".into()), false);
            for w in self.windows.values_mut() {
                w.last_applied = None;
            }
        } else {
            self.activate_mode(None, false);
        }
        let track = enabled && self.config.focus_follows_mouse;
        if track != self.mouse_tracking {
            self.mouse_tracking = track;
            self.effect(Effect::SetMouseMoveTracking(track));
        }
    }

    pub(crate) fn cmd_enable(&mut self, mode: OnOffToggle, fail_if_noop: bool, io: &mut Io) -> i32 {
        let prev = self.enabled;
        let new = match mode {
            OnOffToggle::On => true,
            OnOffToggle::Off => false,
            OnOffToggle::Toggle => !prev,
        };
        if new == prev {
            if fail_if_noop {
                return FAIL;
            }
            return io.succ_msg(if new {
                "Already enabled. Tip: use --fail-if-noop to exit with non-zero code"
            } else {
                "Already disabled. Tip: use --fail-if-noop to exit with non-zero code"
            });
        }
        self.set_enabled_state(new);
        SUCC
    }

    pub(crate) fn cmd_eval(
        &mut self,
        stdin_flag: bool,
        src: Option<&str>,
        env: &Env,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        let (src, forwarded_stdin) = match src {
            Some(s) => (
                s.to_string(),
                if stdin_flag { io.stdin.clone() } else { None },
            ),
            None => (io.stdin.clone().unwrap_or_default(), None),
        };
        let e = match expr::parse(&src) {
            Ok(e) => e,
            Err(err) => return io.fail(err.to_string()),
        };
        let mut sub = Io {
            stdin: forwarded_stdin,
            ..Default::default()
        };
        let code = self.eval_expr(&e, env, &mut sub, q);
        io.stdout.extend(sub.stdout);
        io.stderr.extend(sub.stderr);
        code
    }

    pub(crate) fn eval_expr(
        &mut self,
        e: &Expr,
        env: &Env,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        match e {
            Expr::Command(c) => self.run_command(c, env, io, q),
            Expr::Seq(v) => {
                let mut code = SUCC;
                for x in v {
                    code = self.eval_expr(x, env, io, q);
                }
                code
            }
            Expr::And(a, b) => {
                let code = self.eval_expr(a, env, io, q);
                if code != SUCC {
                    return code;
                }
                self.eval_expr(b, env, io, q)
            }
            Expr::Or(a, b) => {
                let code = self.eval_expr(a, env, io, q);
                if code == SUCC {
                    return code;
                }
                self.eval_expr(b, env, io, q)
            }
            Expr::Pipe(v) => {
                // AeroSpace `runShellPipe`: stdout feeds the next stdin, `set -o pipefail`.
                let mut code = SUCC;
                let mut stdin = io.stdin.clone();
                let mut last_stdout: Vec<String> = Vec::new();
                for x in v {
                    let mut sub = Io {
                        stdin: stdin.take(),
                        ..Default::default()
                    };
                    let c = self.eval_expr(x, env, &mut sub, q);
                    io.stderr.extend(sub.stderr);
                    last_stdout = sub.stdout;
                    stdin = Some(last_stdout.join("\n"));
                    if c != SUCC {
                        code = c;
                    }
                }
                io.stdout.extend(last_stdout);
                code
            }
        }
    }

    pub(crate) fn cmd_mode(&mut self, name: &str, io: &mut Io) -> i32 {
        if !self.config.modes.contains_key(name) {
            let available: Vec<&str> = self.config.modes.keys().map(String::as_str).collect();
            return io.fail(format!(
                "Mode '{name}' doesn't exist. Available modes: {}",
                available.join(",")
            ));
        }
        self.activate_mode(Some(name.to_string()), false);
        SUCC
    }

    pub(crate) fn cmd_reload_config(
        &mut self,
        no_gui: bool,
        dry_run: bool,
        warnings_as_errors: bool,
        io: &mut Io,
    ) -> i32 {
        let loaded = self.load_config_from_disk();
        let mut errors: Vec<String> = loaded.errors.iter().map(|e| e.to_string()).collect();
        let mut warnings: Vec<String> = loaded.warnings.iter().map(|e| e.to_string()).collect();
        let mut shown = loaded.errors.clone();
        if warnings_as_errors {
            shown.extend(loaded.warnings.iter().cloned());
        }
        if !loaded.errors.is_empty() || (warnings_as_errors && !loaded.warnings.is_empty()) {
            self.notice(Notice::ConfigErrors {
                errors: shown,
                no_gui,
            });
        }
        if loaded.errors.is_empty() && !dry_run {
            self.config = loaded.config;
            self.config_src = loaded.src;
            self.config_path = loaded.path;
            self.ensure_persistent_workspaces();
            let mode = match self.mode.clone() {
                Some(m) if self.config.modes.contains_key(&m) => Some(m),
                Some(_) => Some("main".to_string()),
                None => None,
            };
            if self.enabled {
                self.activate_mode(mode, false);
            }
            self.apply_config_side_effects();
            for w in self.windows.values_mut() {
                w.last_applied = None;
            }
        }
        if warnings_as_errors {
            errors.append(&mut warnings);
        }
        if !errors.is_empty() {
            io.out(errors.join("\n\n"));
        }
        if !warnings.is_empty() {
            io.err(warnings.join("\n\n"));
        }
        if errors.is_empty() {
            SUCC
        } else {
            FAIL
        }
    }

    pub(crate) fn cmd_run_callback(
        &mut self,
        cb: &CallbackName,
        env: &Env,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        match cb {
            CallbackName::OnWindowDetected {
                for_every_window: true,
                ..
            } => {
                let ids: Vec<u32> = self
                    .windows
                    .values()
                    .filter(|w| w.is_managed())
                    .map(|w| w.id())
                    .collect();
                let mut code = SUCC;
                for w in ids {
                    code = self.run_on_window_detected(w, io, q).0;
                }
                code
            }
            CallbackName::OnWindowDetected { window_id, .. } => {
                let Some(focus) = self.resolve_target(*window_id, None, env, io) else {
                    return FAIL;
                };
                let Some(w) = focus.window else {
                    return io.fail(NO_WINDOW_IS_FOCUSED);
                };
                self.run_on_window_detected(w, io, q).0
            }
            CallbackName::OnFocusChanged => {
                let Some(focus) = self.resolve_target(None, None, env, io) else {
                    return FAIL;
                };
                self.fire_focus_changed(&focus, io, q)
            }
            CallbackName::OnFocusedMonitorChanged => {
                let Some(focus) = self.resolve_target(None, None, env, io) else {
                    return FAIL;
                };
                self.fire_focused_monitor_changed(&focus, io, q)
            }
        }
    }

    pub(crate) fn cmd_trigger_binding(
        &mut self,
        mode: &str,
        binding: &str,
        env: &Env,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        let Some(m) = self.config.modes.get(mode) else {
            let available: Vec<&str> = self.config.modes.keys().map(String::as_str).collect();
            return io.fail(format!(
                "Mode '{mode}' doesn't exist. Available modes: {}",
                available.join(",")
            ));
        };
        let found = m
            .bindings
            .iter()
            .find(|b| b.notation == binding)
            .or_else(|| {
                m.bindings
                    .iter()
                    .find(|b| b.notation.eq_ignore_ascii_case(binding))
            })
            .map(|b| b.commands.clone());
        match found {
            Some(cmds) => self.run_commands(&cmds, env, io, q),
            None => io.fail(format!(
                "Binding '{binding}' is not presented in mode '{mode}'"
            )),
        }
    }

    pub(crate) fn cmd_volume(
        &mut self,
        action: &VolumeAction,
        no_gui: bool,
        q: &dyn PlatformQuery,
    ) -> i32 {
        let (level, muted) = q.volume();
        let step = 6.25_f64;
        let (new_level, new_muted) = match action {
            VolumeAction::Up => (((level as f64) + step).round().min(100.0) as u8, false),
            VolumeAction::Down => {
                let l = ((level as f64) - step).round().max(0.0) as u8;
                (l, l == 0)
            }
            VolumeAction::MuteToggle => (level, !muted),
            VolumeAction::MuteOn => (level, true),
            VolumeAction::MuteOff => (level, false),
            VolumeAction::Set(n) => {
                let n = (*n).min(100);
                (n, n == 0)
            }
        };
        self.effect(Effect::Volume(action.clone()));
        if !no_gui {
            self.notice(Notice::VolumeHud {
                level: if new_muted { 0 } else { new_level },
                muted: new_muted,
            });
        }
        SUCC
    }
}
