//! Query commands: `list-windows`, `list-workspaces`, `list-monitors`, `list-apps`,
//! `list-modes`, `list-exec-env-vars`, `echo`, `test`/`test-not`, `debug-windows`, plus the
//! `Row` implementation that feeds `%{…}` interpolation.
//!
//! Ported from AeroSpace (MIT), Sources/AppBundle/command/impl/List*Command.swift,
//! EchoCommand.swift, TestCommand.swift, command/format.swift.

use std::collections::{BTreeSet, HashMap};

use windoz_command::format::{json_string, Row, Template, Value, Var};
use windoz_command::{MonitorFilter, OutputOpts, WorkspaceFilter};
use windoz_tree::ContainerTarget;
use windoz_types::{ContainerLayout, Orientation, Pid, PlatformQuery, WindowId};

use super::{Env, Io, FAIL, NO_WINDOW_IS_FOCUSED, SUCC};
use crate::model::Place;
use crate::monitors::regex_contains;
use crate::state::State;

/// Values of one output row (window, workspace, monitor or app).
#[derive(Debug, Clone, Default)]
pub(crate) struct RowData {
    pub vals: HashMap<Var, Value>,
}

impl Row for RowData {
    fn get(&self, var: Var) -> Option<Value> {
        match var {
            Var::Newline => Some(Value::Str("\n".into())),
            Var::Tab => Some(Value::Str("\t".into())),
            _ => self.vals.get(&var).cloned(),
        }
    }
}

impl RowData {
    fn set(&mut self, v: Var, val: Value) {
        self.vals.insert(v, val);
    }
    fn merge(&mut self, other: RowData) {
        for (k, v) in other.vals {
            self.vals.entry(k).or_insert(v);
        }
    }
}

pub(crate) fn layout_string(l: ContainerLayout, o: Orientation) -> &'static str {
    match (l, o) {
        (ContainerLayout::Tiles, Orientation::Horizontal) => "h_tiles",
        (ContainerLayout::Tiles, Orientation::Vertical) => "v_tiles",
        (ContainerLayout::Accordion, Orientation::Horizontal) => "h_accordion",
        (ContainerLayout::Accordion, Orientation::Vertical) => "v_accordion",
        (ContainerLayout::MasterStack, Orientation::Horizontal) => "h_master_stack",
        (ContainerLayout::MasterStack, Orientation::Vertical) => "v_master_stack",
    }
}

const WINDOW_VARS: [Var; 4] = [
    Var::WindowId,
    Var::WindowTitle,
    Var::WindowIsFullscreen,
    Var::WindowParentContainerLayout,
];
const WORKSPACE_VARS: [Var; 4] = [
    Var::Workspace,
    Var::WorkspaceIsFocused,
    Var::WorkspaceIsVisible,
    Var::WorkspaceRootContainerLayout,
];
const MONITOR_VARS: [Var; 4] = [
    Var::MonitorId,
    Var::MonitorAppkitNsscreenScreensId,
    Var::MonitorName,
    Var::MonitorIsMain,
];

impl State {
    pub(crate) fn window_layout_string(&self, w: WindowId) -> String {
        let Some(win) = self.windows.get(&w) else {
            return "NULL-WINDOW-LAYOUT".into();
        };
        match win.place {
            Place::Tree => {
                let Some(ws) = win
                    .workspace
                    .as_ref()
                    .and_then(|ws| self.workspaces.get(ws))
                else {
                    return "NULL-PARENT".into();
                };
                if ws.tree.is_floating(w) {
                    return "floating".into();
                }
                let (l, o) = ws
                    .tree
                    .container_layout(ContainerTarget::ParentOf(w))
                    .unwrap_or_else(|| ws.tree.root_layout());
                layout_string(l, o).into()
            }
            Place::NativeFullscreen => "macos_native_fullscreen".into(),
            Place::HiddenApp => "macos_native_window_of_hidden_app".into(),
            Place::Minimized => "macos_native_minimized".into(),
            Place::Ghost => "ghost".into(),
            Place::Popup => "NULL-WINDOW-LAYOUT".into(),
        }
    }

    pub(crate) fn monitor_row(&self, idx: usize) -> RowData {
        let m = &self.monitors[idx];
        let mut r = RowData::default();
        r.set(Var::MonitorId, Value::Int(m.id as i64));
        r.set(
            Var::MonitorAppkitNsscreenScreensId,
            Value::Int(m.info.appkit_screen_index as i64),
        );
        r.set(Var::MonitorName, Value::Str(m.info.name.clone()));
        r.set(Var::MonitorIsMain, Value::Bool(m.info.is_main));
        r
    }

    pub(crate) fn workspace_row(&self, ws: &str) -> RowData {
        let mut r = RowData::default();
        r.set(Var::Workspace, Value::Str(ws.to_string()));
        r.set(
            Var::WorkspaceIsFocused,
            Value::Bool(self.live_focus().workspace == ws),
        );
        r.set(Var::WorkspaceIsVisible, Value::Bool(self.is_ws_visible(ws)));
        let root = self
            .workspaces
            .get(ws)
            .map(|w| {
                let (l, o) = w.tree.root_layout();
                layout_string(l, o).to_string()
            })
            .unwrap_or_else(|| "h_tiles".into());
        r.set(Var::WorkspaceRootContainerLayout, Value::Str(root));
        r.merge(self.monitor_row(self.workspace_monitor(ws)));
        r
    }

    pub(crate) fn app_row(&self, pid: Pid) -> RowData {
        let app = self.apps.get(&pid);
        let mut r = RowData::default();
        r.set(Var::AppPid, Value::Int(pid as i64));
        r.set(
            Var::AppBundleId,
            Value::Str(
                app.and_then(|a| a.bundle_id.clone())
                    .unwrap_or_else(|| "NULL-APP-BUNDLE-ID".into()),
            ),
        );
        r.set(
            Var::AppName,
            Value::Str(
                app.map(|a| a.name.clone())
                    .unwrap_or_else(|| "NULL-APP-NAME".into()),
            ),
        );
        r.set(
            Var::AppExecPath,
            Value::Str(
                app.and_then(|a| a.exec_path.clone())
                    .unwrap_or_else(|| "NULL-APP-EXEC-PATH".into()),
            ),
        );
        r.set(
            Var::AppBundlePath,
            Value::Str(
                app.and_then(|a| a.bundle_path.clone())
                    .unwrap_or_else(|| "NULL-APP-BUNDLE-PATH".into()),
            ),
        );
        r
    }

    pub(crate) fn window_row(&self, w: WindowId) -> RowData {
        let mut r = RowData::default();
        let Some(win) = self.windows.get(&w) else {
            return r;
        };
        r.set(Var::WindowId, Value::Int(w as i64));
        r.set(Var::WindowTitle, Value::Str(win.info.title.clone()));
        r.set(
            Var::WindowIsFullscreen,
            Value::Bool(self.is_window_fullscreen(w)),
        );
        r.set(
            Var::WindowParentContainerLayout,
            Value::Str(self.window_layout_string(w)),
        );
        r.merge(self.app_row(win.info.pid));
        match self.window_visual_workspace(w) {
            Some(ws) => r.merge(self.workspace_row(&ws)),
            None => {
                for v in WORKSPACE_VARS {
                    r.set(v, Value::Str("NULL-WORKSPACE".into()));
                }
                for v in MONITOR_VARS {
                    r.set(v, Value::Str("NULL-MONITOR".into()));
                }
            }
        }
        r
    }

    /// Row for `echo`/`test`: the target window, or the workspace when it's empty.
    fn target_row(&self, window: Option<WindowId>, ws: &str) -> RowData {
        match window {
            Some(w) => self.window_row(w),
            None => self.workspace_row(ws),
        }
    }

    /// Windows of a workspace as listed by `list-windows` (tree + hidden-app, native fullscreen,
    /// ghost windows).
    pub(crate) fn listed_windows_of(&self, ws: &str) -> Vec<WindowId> {
        let mut v = self
            .workspaces
            .get(ws)
            .map(|w| w.tree.all_windows())
            .unwrap_or_default();
        v.extend(self.special_windows_of(ws));
        v
    }

    fn resolve_monitor_filters(
        &self,
        filters: &[MonitorFilter],
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> Option<BTreeSet<usize>> {
        let mut out = BTreeSet::new();
        for f in filters {
            match f {
                MonitorFilter::All => out.extend(0..self.monitors.len()),
                MonitorFilter::Mouse => {
                    out.insert(self.monitor_approx(q.mouse_position()));
                }
                MonitorFilter::Focused => {
                    out.insert(self.workspace_monitor(&self.live_focus().workspace));
                }
                MonitorFilter::Id(n) => {
                    let n = *n as usize;
                    if n >= 1 && n <= self.monitors.len() {
                        out.insert(n - 1);
                    } else {
                        io.err(format!("Invalid monitor ID: {n}"));
                        return None;
                    }
                }
            }
        }
        Some(out)
    }

    fn output_rows(
        &self,
        output: &OutputOpts,
        default: Template,
        rows: &[RowData],
        io: &mut Io,
    ) -> i32 {
        if output.count {
            io.out(rows.len().to_string());
            return SUCC;
        }
        let tpl = match &output.format {
            Some(f) => match Template::parse(f) {
                Ok(t) => t,
                Err(e) => return io.fail(e),
            },
            None => default,
        };
        let refs: Vec<&dyn Row> = rows.iter().map(|r| r as &dyn Row).collect();
        if output.json {
            if output.format.is_some() {
                if let Some(e) = tpl.json_compatibility_error() {
                    return io.fail(e);
                }
            }
            match tpl.render_json(&refs) {
                Ok(s) => {
                    io.out(s);
                    SUCC
                }
                Err(e) => io.fail(e),
            }
        } else {
            match tpl.render_lines(&refs) {
                Ok(lines) => {
                    for l in lines {
                        io.out(l);
                    }
                    SUCC
                }
                Err(e) => io.fail(e),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cmd_list_windows(
        &mut self,
        focused: bool,
        monitors: &[MonitorFilter],
        workspaces: &[WorkspaceFilter],
        pid: Option<i32>,
        app_bundle_id: Option<&str>,
        output: &OutputOpts,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        let mut windows: Vec<WindowId> = Vec::new();
        if focused {
            match self.focused_window() {
                Some(w) => windows.push(w),
                None => return io.fail(NO_WINDOW_IS_FOCUSED),
            }
        } else {
            let mut wss: BTreeSet<String> = if workspaces.is_empty() {
                self.workspaces.keys().cloned().collect()
            } else {
                let mut s = BTreeSet::new();
                for f in workspaces {
                    match f {
                        WorkspaceFilter::Focused => {
                            s.insert(self.live_focus().workspace);
                        }
                        WorkspaceFilter::Visible => s.extend(self.visible_workspaces()),
                        WorkspaceFilter::Name(n) => {
                            s.insert(n.clone());
                        }
                    }
                }
                s
            };
            if !monitors.is_empty() {
                let Some(ms) = self.resolve_monitor_filters(monitors, io, q) else {
                    return FAIL;
                };
                if ms.is_empty() {
                    return FAIL;
                }
                wss.retain(|w| ms.contains(&self.workspace_monitor(w)));
            }
            for ws in &wss {
                windows.extend(self.listed_windows_of(ws));
            }
            if let Some(pid) = pid {
                windows.retain(|w| self.windows.get(w).map(|x| x.info.pid) == Some(pid));
            }
            if let Some(b) = app_bundle_id {
                windows.retain(|w| {
                    self.windows
                        .get(w)
                        .and_then(|x| self.apps.get(&x.info.pid))
                        .and_then(|a| a.bundle_id.as_deref())
                        == Some(b)
                });
            }
        }
        let key = |w: &WindowId| {
            let win = self.windows.get(w);
            let app = win.map(|x| self.app_name(x.info.pid)).unwrap_or_default();
            let title = win.map(|x| x.info.title.clone()).unwrap_or_default();
            (app, title, *w)
        };
        windows.sort_by_key(key);
        let rows: Vec<RowData> = windows.iter().map(|w| self.window_row(*w)).collect();
        self.output_rows(output, Template::default_list_windows(), &rows, io)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cmd_list_workspaces(
        &mut self,
        monitors: &[MonitorFilter],
        visible: Option<bool>,
        empty: Option<bool>,
        _focused: bool,
        output: &OutputOpts,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        let mut result = self.sorted_workspace_names();
        if let Some(v) = visible {
            result.retain(|w| self.is_ws_visible(w) == v);
        }
        if !monitors.is_empty() {
            let Some(ms) = self.resolve_monitor_filters(monitors, io, q) else {
                return FAIL;
            };
            if ms.is_empty() {
                return FAIL;
            }
            result.retain(|w| ms.contains(&self.workspace_monitor(w)));
        }
        if let Some(e) = empty {
            result.retain(|w| self.ws_is_empty(w) == e);
        }
        let rows: Vec<RowData> = result.iter().map(|w| self.workspace_row(w)).collect();
        self.output_rows(output, Template::default_list_workspaces(), &rows, io)
    }

    pub(crate) fn cmd_list_monitors(
        &mut self,
        focused: Option<bool>,
        mouse: Option<bool>,
        output: &OutputOpts,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        let focus_ws = self.live_focus().workspace;
        let mut result: Vec<usize> = (0..self.monitors.len()).collect();
        if let Some(f) = focused {
            result.retain(|&m| (self.visible_ws_of(m).as_deref() == Some(focus_ws.as_str())) == f);
        }
        if let Some(mo) = mouse {
            let mouse_monitor = self.monitor_approx(q.mouse_position());
            let mouse_ws = self.visible_ws_of(mouse_monitor);
            result.retain(|&m| (self.visible_ws_of(m) == mouse_ws) == mo);
        }
        let rows: Vec<RowData> = result.iter().map(|m| self.monitor_row(*m)).collect();
        self.output_rows(output, Template::default_list_monitors(), &rows, io)
    }

    pub(crate) fn cmd_list_apps(
        &mut self,
        hidden: Option<bool>,
        output: &OutputOpts,
        io: &mut Io,
    ) -> i32 {
        let mut pids: Vec<Pid> = self.apps.keys().copied().collect();
        if let Some(h) = hidden {
            pids.retain(|p| self.apps.get(p).map(|a| a.is_hidden) == Some(h));
        }
        let rows: Vec<RowData> = pids.iter().map(|p| self.app_row(*p)).collect();
        self.output_rows(output, Template::default_list_apps(), &rows, io)
    }

    pub(crate) fn cmd_list_modes(
        &mut self,
        current: bool,
        count: bool,
        json: bool,
        io: &mut Io,
    ) -> i32 {
        let modes: Vec<String> = if current {
            vec![self.mode.clone().unwrap_or_else(|| "main".into())]
        } else {
            self.config.modes.keys().cloned().collect()
        };
        if count {
            io.out(modes.len().to_string());
        } else if json {
            if modes.is_empty() {
                io.out("[\n\n]");
            } else {
                let items: Vec<String> = modes
                    .iter()
                    .map(|m| format!("  {{\n    \"mode-id\" : {}\n  }}", json_string(m)))
                    .collect();
                io.out(format!("[\n{}\n]", items.join(",\n")));
            }
        } else {
            for m in modes {
                io.out(m);
            }
        }
        SUCC
    }

    pub(crate) fn cmd_list_exec_env_vars(&mut self, io: &mut Io) -> i32 {
        for (k, v) in self.exec_base_env() {
            io.out(format!("{k}={v}"));
        }
        SUCC
    }

    pub(crate) fn cmd_echo(
        &mut self,
        to_stderr: bool,
        window_id: Option<WindowId>,
        strings: &[String],
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let row = self.target_row(focus.window, &focus.workspace);
        for s in strings {
            let tpl = match Template::parse(s) {
                Ok(t) => t,
                Err(e) => return io.fail(e),
            };
            match tpl.render_lines(&[&row as &dyn Row]) {
                Ok(lines) => {
                    for l in lines {
                        if to_stderr {
                            io.err(l);
                        } else {
                            io.out(l);
                        }
                    }
                }
                Err(e) => {
                    if focus.window.is_none()
                        && tpl
                            .vars()
                            .iter()
                            .any(|v| WINDOW_VARS.contains(v) || is_app_var(*v))
                    {
                        return io.fail(NO_WINDOW_IS_FOCUSED);
                    }
                    return io.fail(e);
                }
            }
        }
        SUCC
    }

    pub(crate) fn cmd_test(
        &mut self,
        negate: bool,
        lhs: &str,
        regex: bool,
        rhs: &str,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(None, None, env, io) else {
            return FAIL;
        };
        let row = self.target_row(focus.window, &focus.workspace);
        let tpl = match Template::parse(lhs) {
            Ok(t) => t,
            Err(e) => return io.fail(e),
        };
        let vars = tpl.vars();
        let value = match vars.as_slice() {
            [v] if tpl.0.len() == 1 => match row.get(*v) {
                Some(val) => (val, v.name()),
                None => return io.fail(NO_WINDOW_IS_FOCUSED),
            },
            _ => match tpl.render_lines(&[&row as &dyn Row]) {
                Ok(lines) => (Value::Str(lines.join("\n")), lhs),
                Err(_) => return io.fail(NO_WINDOW_IS_FOCUSED),
            },
        };
        let (lhs_val, name) = value;
        let incompatible = |t: &str| {
            format!(
                "Interpolation variable: '{name}' has a type of {t}. The {t} type is not compatible with '~=' operator."
            )
        };
        let result: Result<bool, String> = match (&lhs_val, regex) {
            (Value::Bool(_), true) => Err(incompatible("Bool")),
            (Value::Int(_), true) => Err(incompatible("Int")),
            (Value::Bool(b), false) => match rhs {
                "true" => Ok(*b),
                "false" => Ok(!*b),
                _ => Err(format!("Can't convert String '{rhs}' to Bool")),
            },
            (Value::Int(i), false) => rhs
                .parse::<i64>()
                .map(|r| r == *i)
                .map_err(|_| format!("Can't convert String '{rhs}' to Int")),
            (Value::Str(s), false) => Ok(s == rhs),
            (Value::Str(s), true) => regex_contains(s, rhs),
        };
        match result {
            Ok(b) => {
                if b != negate {
                    SUCC
                } else {
                    1
                }
            }
            Err(e) => io.fail(e),
        }
    }

    pub(crate) fn cmd_debug_windows(&mut self, window_id: Option<WindowId>, io: &mut Io) -> i32 {
        match window_id {
            Some(w) => match self.debug_window(w) {
                Some(s) => {
                    io.out(s);
                    SUCC
                }
                None => io.fail(format!("Can't find window with ID {w}")),
            },
            None => {
                io.out(self.debug_dump());
                SUCC
            }
        }
    }
}

fn is_app_var(v: Var) -> bool {
    matches!(
        v,
        Var::AppBundleId | Var::AppName | Var::AppPid | Var::AppExecPath | Var::AppBundlePath
    )
}
