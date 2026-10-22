//! Command execution: environment/target resolution, the dispatcher, and the CLI entry point.
//!
//! Exit codes follow AeroSpace: 0 success, 2 failure (`test`: 0 true, 1 false, 2 error).

mod focus;
mod misc;
mod query;
mod tree;
mod workspace;

use windoz_command::Command;
use windoz_types::{PlatformQuery, WindowId};

use crate::model::LiveFocus;
use crate::state::{State, APP_NAME};
use crate::CommandOutput;

pub(crate) const SUCC: i32 = 0;
pub(crate) const FAIL: i32 = 2;

pub(crate) const NO_WINDOW_IS_FOCUSED: &str = "No window is focused";

/// AeroSpace `CmdEnv`: the `AEROSPACE_WINDOW_ID` / `AEROSPACE_WORKSPACE` context of a command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Env {
    pub window_id: Option<WindowId>,
    pub workspace: Option<String>,
}

/// Collected output of a command run (AeroSpace `CmdIo`).
#[derive(Debug, Clone, Default)]
pub(crate) struct Io {
    pub stdout: Vec<String>,
    pub stderr: Vec<String>,
    pub stdin: Option<String>,
}

impl Io {
    pub fn out(&mut self, s: impl Into<String>) {
        self.stdout.push(s.into());
    }
    pub fn err(&mut self, s: impl Into<String>) {
        self.stderr.push(s.into());
    }
    /// `err` + FAIL, for `return io.fail(...)`.
    pub fn fail(&mut self, s: impl Into<String>) -> i32 {
        self.err(s);
        FAIL
    }
    /// `err` + SUCC (AeroSpace `.succ(io.err(...))`, used for "noop" messages).
    pub fn succ_msg(&mut self, s: impl Into<String>) -> i32 {
        self.err(s);
        SUCC
    }
}

pub(crate) fn from_bool(b: bool) -> i32 {
    if b {
        SUCC
    } else {
        FAIL
    }
}

impl State {
    /// Run a config command list (binding, callback). AeroSpace 0.21.3 parses TOML arrays as a
    /// shell sequence (`Shell.seq`, parseConfig.swift `parseShellOfCommandsForConfig`): every
    /// command runs, the last exit code wins. That's what lets `['join-with down', 'mode main']`
    /// return to the main mode when the join fails.
    pub fn run_commands(
        &mut self,
        cmds: &[Command],
        env: &Env,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        let mut code = SUCC;
        for c in cmds {
            code = self.run_command(c, env, io, q);
        }
        code
    }

    /// Run one command and refresh the model afterwards (AeroSpace runs `refreshModel` after
    /// every command: GC, focus callbacks, normalization).
    pub fn run_command(
        &mut self,
        cmd: &Command,
        env: &Env,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        let code = self.exec_command(cmd, env, io, q);
        self.after_command(q);
        code
    }

    pub fn after_command(&mut self, q: &dyn PlatformQuery) {
        self.ensure_visible_workspaces();
        self.gc_workspaces();
        self.check_focus_changes(q);
        self.run_pending_mode_callbacks(q);
        self.normalize_all();
    }

    pub fn normalize_all(&mut self) {
        let opts = windoz_tree::NormalizeOpts {
            flatten_containers: self.config.enable_normalization_flatten_containers,
            opposite_orientation_for_nested_containers: self
                .config
                .enable_normalization_opposite_orientation_for_nested_containers,
        };
        for ws in self.workspaces.values_mut() {
            ws.tree.normalize(opts);
        }
        // Normalization may move a container's most recent child; keep the focused window MRU.
        if let Some(w) = self.focus.window {
            self.mark_most_recent(w);
        }
    }

    /// AeroSpace `resolveTargetOrReportError`: `--window-id` / `--workspace` flags, then the
    /// env context, then the real focus.
    pub fn resolve_target(
        &mut self,
        flag_window: Option<WindowId>,
        flag_workspace: Option<&str>,
        env: &Env,
        io: &mut Io,
    ) -> Option<LiveFocus> {
        if let Some(w) = flag_window {
            if self.windows.contains_key(&w) {
                return self.window_focus_or_report(w, io);
            }
            io.err(format!("Invalid <window-id> {w} passed to --window-id"));
            return None;
        }
        if let Some(ws) = flag_workspace {
            self.ensure_ws(ws);
            return Some(self.workspace_live_focus(ws));
        }
        if let Some(w) = env.window_id {
            if self.windows.contains_key(&w) {
                return self.window_focus_or_report(w, io);
            }
            io.err(format!(
                "Invalid <window-id> {w} specified in AEROSPACE_WINDOW_ID env variable"
            ));
            return None;
        }
        if let Some(ws) = &env.workspace {
            self.ensure_ws(ws);
            return Some(self.workspace_live_focus(ws));
        }
        Some(self.live_focus())
    }

    fn window_focus_or_report(&self, w: WindowId, io: &mut Io) -> Option<LiveFocus> {
        match self.window_live_focus(w) {
            Some(f) => Some(f),
            None => {
                io.err(format!(
                    "Window {w} doesn't belong to any monitor. And thus can't even define a focused workspace"
                ));
                None
            }
        }
    }

    fn exec_command(
        &mut self,
        cmd: &Command,
        env: &Env,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        use Command as C;
        match cmd {
            C::BalanceSizes { workspace } => self.cmd_balance_sizes(workspace.as_deref(), env, io),
            C::Close {
                quit_if_last_window,
                window_id,
            } => self.cmd_close(*quit_if_last_window, *window_id, env, io),
            C::CloseAllWindowsButCurrent {
                quit_if_last_window,
            } => self.cmd_close_all_but_current(*quit_if_last_window, env, io),
            C::Config(query) => self.cmd_config(query, io),
            C::DebugWindows { window_id } => self.cmd_debug_windows(*window_id, io),
            C::Echo {
                stderr,
                window_id,
                strings,
            } => self.cmd_echo(*stderr, *window_id, strings, env, io),
            C::Enable { mode, fail_if_noop } => self.cmd_enable(*mode, *fail_if_noop, io),
            C::Eval { stdin, expr } => self.cmd_eval(*stdin, expr.as_deref(), env, io, q),
            C::ExecAndForget { script } => {
                self.exec_script(script, env);
                SUCC
            }
            C::False => FAIL,
            C::True => SUCC,
            C::FlattenWorkspaceTree { workspace } => {
                self.cmd_flatten(workspace.as_deref(), env, io)
            }
            C::Focus {
                target,
                ignore_floating,
                boundaries,
                boundaries_action,
                fail_if_fullscreen,
                fail_if_macos_native_fullscreen,
            } => self.cmd_focus(
                target,
                *ignore_floating,
                *boundaries,
                *boundaries_action,
                *fail_if_fullscreen,
                *fail_if_macos_native_fullscreen,
                env,
                io,
            ),
            C::FocusBackAndForth => self.cmd_focus_back_and_forth(io),
            C::FocusMonitor {
                target,
                wrap_around,
            } => self.cmd_focus_monitor(target, *wrap_around, env, io),
            C::Fullscreen {
                mode,
                window_id,
                no_outer_gaps,
                fail_if_noop,
            } => self.cmd_fullscreen(*mode, *window_id, *no_outer_gaps, *fail_if_noop, env, io),
            C::JoinWith {
                direction,
                window_id,
            } => self.cmd_join_with(*direction, *window_id, env, io),
            C::Layout {
                targets,
                window_id,
                workspace,
                root,
                fail_if_noop,
            } => self.cmd_layout(
                targets,
                *window_id,
                workspace.as_deref(),
                *root,
                *fail_if_noop,
                env,
                io,
            ),
            C::ListApps {
                macos_native_hidden,
                output,
            } => self.cmd_list_apps(*macos_native_hidden, output, io),
            C::ListExecEnvVars => self.cmd_list_exec_env_vars(io),
            C::ListModes {
                current,
                count,
                json,
            } => self.cmd_list_modes(*current, *count, *json, io),
            C::ListMonitors {
                focused,
                mouse,
                output,
            } => self.cmd_list_monitors(*focused, *mouse, output, io, q),
            C::ListWindows {
                focused,
                monitors,
                workspaces,
                pid,
                app_bundle_id,
                output,
            } => self.cmd_list_windows(
                *focused,
                monitors,
                workspaces,
                *pid,
                app_bundle_id.as_deref(),
                output,
                io,
                q,
            ),
            C::ListWorkspaces {
                monitors,
                visible,
                empty,
                focused,
                output,
            } => self.cmd_list_workspaces(monitors, *visible, *empty, *focused, output, io, q),
            C::MacosNativeFullscreen {
                mode,
                window_id,
                fail_if_noop,
            } => self.cmd_macos_native_fullscreen(*mode, *window_id, *fail_if_noop, env, io),
            C::MacosNativeMinimize { window_id } => {
                self.cmd_macos_native_minimize(*window_id, env, io)
            }
            C::Mode { name } => self.cmd_mode(name, io),
            C::Move {
                direction,
                window_id,
                boundaries,
                boundaries_action,
                fail_if_fullscreen,
                fail_if_macos_native_fullscreen,
            } => self.cmd_move(
                *direction,
                *window_id,
                *boundaries,
                *boundaries_action,
                *fail_if_fullscreen,
                *fail_if_macos_native_fullscreen,
                env,
                io,
            ),
            C::MoveMouse {
                position,
                fail_if_noop,
            } => self.cmd_move_mouse(*position, *fail_if_noop, env, io, q),
            C::MoveNodeToMonitor {
                target,
                window_id,
                focus_follows_window,
                wrap_around,
                fail_if_noop,
            } => self.cmd_move_node_to_monitor(
                target,
                *window_id,
                *focus_follows_window,
                *wrap_around,
                *fail_if_noop,
                env,
                io,
            ),
            C::MoveNodeToWorkspace {
                target,
                window_id,
                focus_follows_window,
                wrap_around,
                fail_if_noop,
                stdin,
            } => self.cmd_move_node_to_workspace(
                target,
                *window_id,
                *focus_follows_window,
                *wrap_around,
                *fail_if_noop,
                *stdin,
                env,
                io,
            ),
            C::MoveWorkspaceToMonitor {
                workspace,
                target,
                wrap_around,
            } => self.cmd_move_workspace_to_monitor(
                workspace.as_deref(),
                target,
                *wrap_around,
                env,
                io,
            ),
            C::ReloadConfig {
                no_gui,
                dry_run,
                warnings_as_errors,
            } => self.cmd_reload_config(*no_gui, *dry_run, *warnings_as_errors, io),
            C::Resize {
                dimension,
                amount,
                window_id,
            } => self.cmd_resize(*dimension, *amount, *window_id, env, io),
            C::RunCallback(cb) => self.cmd_run_callback(cb, env, io, q),
            C::Split { arg, window_id } => self.cmd_split(*arg, *window_id, env, io),
            C::Subscribe { .. } => {
                io.fail("'subscribe' is handled by the server connection, not as a command")
            }
            C::SummonWorkspace { name, fail_if_noop } => {
                self.cmd_summon_workspace(name, *fail_if_noop, io)
            }
            C::Swap {
                target,
                window_id,
                swap_focus,
                wrap_around,
            } => self.cmd_swap(target, *window_id, *swap_focus, *wrap_around, env, io),
            C::Test {
                negate,
                lhs,
                regex,
                rhs,
            } => self.cmd_test(*negate, lhs, *regex, rhs, env, io),
            C::TriggerBinding { mode, binding } => {
                self.cmd_trigger_binding(mode, binding, env, io, q)
            }
            C::Volume { action, no_gui } => self.cmd_volume(action, *no_gui, q),
            C::Workspace {
                target,
                auto_back_and_forth,
                fail_if_noop,
                wrap_around,
                stdin,
            } => self.cmd_workspace(
                target,
                *auto_back_and_forth,
                *fail_if_noop,
                *wrap_around,
                *stdin,
                env,
                io,
            ),
            C::WorkspaceBackAndForth => self.cmd_workspace_back_and_forth(),
            C::LayoutPreset { arg, workspace } => {
                self.cmd_layout_preset(arg, workspace.as_deref(), env, io)
            }
            #[allow(unreachable_patterns)]
            _ => io.fail("This command is not supported by windoz yet"),
        }
    }

    /// `reload-config` outside the CLI (auto-reload watcher, menu bar).
    pub fn reload_config_now(&mut self, no_gui: bool, q: &dyn PlatformQuery) -> CommandOutput {
        let mut io = Io::default();
        let code = self.cmd_reload_config(no_gui, false, false, &mut io);
        self.after_command(q);
        self.finish_session(q);
        CommandOutput {
            exit_code: code,
            stdout: io.stdout.join("\n"),
            stderr: io.stderr.join("\n"),
        }
    }

    /// CLI entry point: parse argv, run, finish the session.
    pub fn run_cli(
        &mut self,
        args: &[String],
        window_id: Option<WindowId>,
        workspace: Option<String>,
        stdin: Option<String>,
        q: &dyn PlatformQuery,
    ) -> CommandOutput {
        if windoz_command::is_help_request(args) {
            // `windoz --help` / `windoz -h` (no subcommand) is the top-level help.
            let name = args
                .first()
                .map(String::as_str)
                .filter(|a| !matches!(*a, "-h" | "--help"));
            let usage = windoz_command::usage(name).unwrap_or_default();
            return CommandOutput {
                exit_code: SUCC,
                stdout: usage,
                stderr: String::new(),
            };
        }
        let cmd = match windoz_command::parse_args(args) {
            Ok(c) => c,
            Err(e) => {
                return CommandOutput {
                    exit_code: FAIL,
                    stdout: String::new(),
                    stderr: e.to_string(),
                }
            }
        };
        if !self.enabled && !matches!(cmd, Command::Enable { .. }) {
            return CommandOutput {
                exit_code: FAIL,
                stdout: String::new(),
                stderr: format!(
                    "{APP_NAME} server is disabled and doesn't accept commands. You can use '{APP_NAME} enable on' to enable the server"
                ),
            };
        }
        let env = Env {
            window_id,
            workspace,
        };
        let mut io = Io {
            stdin,
            ..Default::default()
        };
        let code = self.run_command(&cmd, &env, &mut io, q);
        self.finish_session(q);
        CommandOutput {
            exit_code: code,
            stdout: io.stdout.join("\n"),
            stderr: io.stderr.join("\n"),
        }
    }
}
