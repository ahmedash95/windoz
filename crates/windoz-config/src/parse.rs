//! TOML → `Config`. Ported from AeroSpace (MIT), `Sources/AppBundle/config/parse*.swift`.

use std::collections::BTreeMap;

use toml::Value;
use windoz_command::expr::{self, Expr};
use windoz_command::{
    exec_and_forget_script, parse_monitor_pattern, Command, LayoutPresetArg, MonitorPattern,
    WorkspaceTarget,
};
use windoz_types::ContainerLayout;

use crate::keys::{self, KeyMappingPreset};
use crate::{
    AppWorkspaceMemory, Binding, Config, ConfigError, DefaultOrientation, ExecConfig, GapValue,
    Gaps, LayoutPreset, Mode, ParsedConfig, PresetKind, WindowDetectedCallback,
};

const MAX_CONFIG_VERSION: i64 = 2;

struct Ctx {
    errors: Vec<ConfigError>,
    warnings: Vec<ConfigError>,
    preset: KeyMappingPreset,
    key_overrides: BTreeMap<String, u16>,
    preset_names: Vec<String>,
}

impl Ctx {
    fn err(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.errors.push(ConfigError {
            key_path: path.into(),
            message: message.into(),
        });
    }
}

fn key(path: &str, k: &str) -> String {
    if path.is_empty() {
        k.to_string()
    } else {
        format!("{path}.{k}")
    }
}

fn idx(path: &str, i: usize) -> String {
    format!("{path}[{i}]")
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::String(_) => "String",
        Value::Integer(_) => "Int",
        Value::Float(_) => "Double",
        Value::Boolean(_) => "Bool",
        Value::Datetime(_) => "Datetime",
        Value::Array(_) => "Array",
        Value::Table(_) => "Table",
    }
}

fn expected(expected: &str, v: &Value) -> String {
    format!(
        "Expected type is '{expected}'. But actual type is '{}'",
        type_name(v)
    )
}

fn expected_any(expected: &[&str], v: &Value) -> String {
    format!(
        "Expected types are {}. But actual type is '{}'",
        expected
            .iter()
            .map(|e| format!("'{}'", e.to_lowercase()))
            .collect::<Vec<_>>()
            .join(" or "),
        type_name(v).to_lowercase()
    )
}

fn get_bool(c: &mut Ctx, v: &Value, path: &str) -> Option<bool> {
    match v {
        Value::Boolean(b) => Some(*b),
        _ => {
            c.err(path, expected("Bool", v));
            None
        }
    }
}

fn get_str<'a>(c: &mut Ctx, v: &'a Value, path: &str) -> Option<&'a str> {
    match v {
        Value::String(s) => Some(s),
        _ => {
            c.err(path, expected("String", v));
            None
        }
    }
}

fn get_u32(c: &mut Ctx, v: &Value, path: &str) -> Option<u32> {
    match v {
        Value::Integer(i) if *i >= 0 && *i <= u32::MAX as i64 => Some(*i as u32),
        Value::Integer(i) => {
            c.err(path, format!("{i} must be a non-negative number"));
            None
        }
        _ => {
            c.err(path, expected("Int", v));
            None
        }
    }
}

fn get_table<'a>(c: &mut Ctx, v: &'a Value, path: &str) -> Option<&'a toml::Table> {
    match v {
        Value::Table(t) => Some(t),
        _ => {
            c.err(path, expected("Table", v));
            None
        }
    }
}

fn get_string_array(c: &mut Ctx, v: &Value, path: &str) -> Option<Vec<String>> {
    let Value::Array(a) = v else {
        c.err(path, expected("Array", v));
        return None;
    };
    let mut out = Vec::new();
    let mut ok = true;
    for (i, e) in a.iter().enumerate() {
        match get_str(c, e, &idx(path, i)) {
            Some(s) => out.push(s.to_string()),
            None => ok = false,
        }
    }
    ok.then_some(out)
}

fn unknown_key(c: &mut Ctx, path: &str, root: bool) {
    c.err(
        path,
        if root {
            "Unknown top-level key"
        } else {
            "Unknown key"
        },
    );
}

// ---------------------------------------------------------------------------------------------
// Commands

/// Check `layout-preset <name>` references against the defined presets.
fn validate_command(c: &mut Ctx, cmd: &Command, path: &str) {
    if let Command::LayoutPreset {
        arg: LayoutPresetArg::Name(name),
        ..
    } = cmd
    {
        if !c.preset_names.iter().any(|n| n == name) {
            let known = c.preset_names.join(", ");
            c.err(
                path,
                format!("Unknown layout preset '{name}'. Defined presets: {known}"),
            );
        }
    }
}

fn parse_command_str(c: &mut Ctx, s: &str, path: &str) -> Vec<Command> {
    if let Some(script) = exec_and_forget_script(s) {
        return vec![Command::ExecAndForget { script }];
    }
    let e = match expr::parse(s) {
        Ok(e) => e,
        Err(e) => {
            c.err(path, e.message);
            return Vec::new();
        }
    };
    for cmd in e.commands() {
        validate_command(c, cmd, path);
    }
    match e {
        Expr::Command(cmd) => vec![cmd],
        Expr::Seq(items) if items.iter().all(|x| matches!(x, Expr::Command(_))) => items
            .into_iter()
            .filter_map(|x| match x {
                Expr::Command(cmd) => Some(cmd),
                _ => None,
            })
            .collect(),
        _ => vec![Command::Eval {
            stdin: false,
            expr: Some(s.trim().to_string()),
        }],
    }
}

/// `'cmd'` or `['cmd1', 'cmd2']` (AeroSpace `parseShellOfCommandsForConfig`).
fn parse_commands(c: &mut Ctx, v: &Value, path: &str) -> Vec<Command> {
    match v {
        Value::String(s) => parse_command_str(c, s, path),
        Value::Array(a) => {
            let mut out = Vec::new();
            for (i, e) in a.iter().enumerate() {
                let p = idx(path, i);
                match e {
                    Value::String(s) => out.extend(parse_command_str(c, s, &p)),
                    _ => c.err(p, expected("String", e)),
                }
            }
            out
        }
        _ => {
            c.err(path, expected_any(&["string", "array"], v));
            Vec::new()
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Sections

fn monitor_pattern_value(c: &mut Ctx, v: &Value, path: &str) -> Option<MonitorPattern> {
    let raw = match v {
        Value::String(s) => s.clone(),
        Value::Integer(i) => i.to_string(),
        _ => {
            c.err(path, expected_any(&["string", "int"], v));
            return None;
        }
    };
    match parse_monitor_pattern(&raw) {
        Ok(p) => Some(p),
        Err(e) => {
            c.err(path, e);
            None
        }
    }
}

fn parse_force_assignment(
    c: &mut Ctx,
    v: &Value,
    path: &str,
) -> BTreeMap<String, Vec<MonitorPattern>> {
    let mut out = BTreeMap::new();
    let Some(t) = get_table(c, v, path) else {
        return out;
    };
    for (ws, raw) in t {
        let p = key(path, ws);
        let patterns = match raw {
            Value::Array(a) => a
                .iter()
                .enumerate()
                .filter_map(|(i, e)| monitor_pattern_value(c, e, &idx(&p, i)))
                .collect(),
            other => monitor_pattern_value(c, other, &p).into_iter().collect(),
        };
        out.insert(ws.clone(), patterns);
    }
    out
}

/// Constant `10` or per monitor `[{ monitor.main = 16 }, { monitor."re" = 32 }, 24]`.
/// Ported from AeroSpace (MIT), `DynamicConfigValue.swift`.
fn parse_gap(c: &mut Ctx, v: &Value, path: &str) -> GapValue {
    match v {
        Value::Integer(_) => GapValue::Constant(get_u32(c, v, path).unwrap_or(0)),
        Value::Array(a) => {
            let Some(last) = a.last() else {
                c.err(path, "The array must not be empty");
                return GapValue::Constant(0);
            };
            let Value::Integer(_) = last else {
                c.err(path, "The last item in the array must be of type Int");
                return GapValue::Constant(0);
            };
            let Some(default) = get_u32(c, last, &idx(path, a.len() - 1)) else {
                return GapValue::Constant(0);
            };
            if a.len() == 1 {
                c.err(path, "The array must contain at least one monitor pattern");
                return GapValue::Constant(0);
            }
            let mut rules = Vec::new();
            for (i, e) in a[..a.len() - 1].iter().enumerate() {
                let p = idx(path, i);
                let Some(t) = get_table(c, e, &p) else {
                    continue;
                };
                let Some(inner) = t.get("monitor").filter(|_| t.len() == 1) else {
                    c.err(p, "The table is expected to have a single key 'monitor'");
                    continue;
                };
                let p = key(&p, "monitor");
                let Some(inner) = get_table(c, inner, &p) else {
                    continue;
                };
                if inner.len() != 1 {
                    c.err(p, "The table is expected to have a single key");
                    continue;
                }
                let Some((pattern, value)) = inner.iter().next() else {
                    continue;
                };
                let p = key(&p, pattern);
                let Some(pattern) = monitor_pattern_value(c, &Value::String(pattern.clone()), &p)
                else {
                    continue;
                };
                let Some(value) = get_u32(c, value, &p) else {
                    continue;
                };
                rules.push((pattern, value));
            }
            GapValue::PerMonitor { rules, default }
        }
        _ => {
            c.err(
                path,
                format!("Unsupported type: {}, expected: Int or array", type_name(v)),
            );
            GapValue::Constant(0)
        }
    }
}

fn parse_gaps(c: &mut Ctx, v: &Value, path: &str) -> Gaps {
    let mut g = Gaps::zero();
    let Some(t) = get_table(c, v, path) else {
        return g;
    };
    for (k, sub) in t {
        let p = key(path, k);
        match k.as_str() {
            "inner" => {
                let Some(st) = get_table(c, sub, &p) else {
                    continue;
                };
                for (k2, val) in st {
                    let p2 = key(&p, k2);
                    match k2.as_str() {
                        "horizontal" => g.inner_horizontal = parse_gap(c, val, &p2),
                        "vertical" => g.inner_vertical = parse_gap(c, val, &p2),
                        _ => unknown_key(c, &p2, false),
                    }
                }
            }
            "outer" => {
                let Some(st) = get_table(c, sub, &p) else {
                    continue;
                };
                for (k2, val) in st {
                    let p2 = key(&p, k2);
                    match k2.as_str() {
                        "left" => g.outer_left = parse_gap(c, val, &p2),
                        "bottom" => g.outer_bottom = parse_gap(c, val, &p2),
                        "top" => g.outer_top = parse_gap(c, val, &p2),
                        "right" => g.outer_right = parse_gap(c, val, &p2),
                        _ => unknown_key(c, &p2, false),
                    }
                }
            }
            _ => unknown_key(c, &p, false),
        }
    }
    g
}

/// Validate `${VAR}` interpolation syntax (AeroSpace `interpolate`); expansion happens at exec
/// time in core. References to other overridden variables are rejected like AeroSpace does.
fn check_env_value(c: &mut Ctx, value: &str, own: &str, overridden: &[String], path: &str) {
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && chars.get(i + 1) == Some(&'{') {
            let mut j = i + 2;
            let mut name = String::new();
            loop {
                match chars.get(j) {
                    None => {
                        c.err(path, "Unbalanced curly braces");
                        return;
                    }
                    Some('}') => break,
                    Some('{') | Some('$') => {
                        c.err(
                            path,
                            format!("Can't parse '{name}{}' inside interpolation", chars[j]),
                        );
                        return;
                    }
                    Some(ch) => name.push(*ch),
                }
                j += 1;
            }
            if name != own && overridden.contains(&name) {
                c.err(
                    path,
                    format!(
                        "Env variable '{name}' isn't presented in windoz env vars, or not available for interpolation (because it's mutated)"
                    ),
                );
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
}

fn parse_exec(c: &mut Ctx, v: &Value, path: &str) -> ExecConfig {
    let mut e = ExecConfig {
        inherit_env_vars: true,
        env_vars: BTreeMap::new(),
    };
    let Some(t) = get_table(c, v, path) else {
        return ExecConfig::default();
    };
    for (k, val) in t {
        let p = key(path, k);
        match k.as_str() {
            "inherit-env-vars" => {
                if let Some(b) = get_bool(c, val, &p) {
                    e.inherit_env_vars = b;
                }
            }
            "env-vars" => {
                let Some(vars) = get_table(c, val, &p) else {
                    continue;
                };
                let names: Vec<String> = vars.keys().cloned().collect();
                for (name, raw) in vars {
                    let p2 = key(&p, name);
                    if name == "PWD" {
                        c.err(p2.clone(), "Changing 'PWD' is not allowed");
                    }
                    let Some(s) = get_str(c, raw, &p2) else {
                        continue;
                    };
                    check_env_value(c, s, name, &names, &p2);
                    e.env_vars.insert(name.clone(), s.to_string());
                }
            }
            _ => unknown_key(c, &p, false),
        }
    }
    e
}

fn parse_key_mapping(c: &mut Ctx, v: &Value, path: &str) {
    let Some(t) = get_table(c, v, path) else {
        return;
    };
    for (k, val) in t {
        let p = key(path, k);
        match k.as_str() {
            "preset" => {
                let Some(s) = get_str(c, val, &p) else {
                    continue;
                };
                match KeyMappingPreset::parse(s) {
                    Some(preset) => c.preset = preset,
                    None => c.err(
                        p,
                        format!("Can't parse '{s}'.\nPossible values: (qwerty|dvorak|colemak)"),
                    ),
                }
            }
            "key-notation-to-key-code" => {
                let Some(map) = get_table(c, val, &p) else {
                    continue;
                };
                for (notation, code) in map {
                    if notation.chars().any(char::is_whitespace)
                        || notation.contains('-')
                        || notation.is_empty()
                    {
                        c.err(p.clone(), format!("'{notation}' is invalid key notation"));
                        continue;
                    }
                    let p2 = key(&p, notation);
                    let resolved = match code {
                        Value::String(name) => keys::qwerty_key_code(name)
                            .ok_or(format!("'{name}' is invalid key code")),
                        // windoz extension: a raw kVK virtual key code
                        Value::Integer(i) if (0..=0x7F).contains(i) => Ok(*i as u16),
                        Value::Integer(i) => Err(format!("{i} is invalid key code")),
                        other => Err(expected("String", other)),
                    };
                    match resolved {
                        Ok(code) => {
                            c.key_overrides.insert(notation.clone(), code);
                        }
                        Err(e) => c.err(p2, e),
                    }
                }
            }
            _ => unknown_key(c, &p, false),
        }
    }
}

fn parse_modes(c: &mut Ctx, v: &Value, path: &str) -> BTreeMap<String, Mode> {
    let mut modes = BTreeMap::new();
    let Some(t) = get_table(c, v, path) else {
        return modes;
    };
    for (name, mode_v) in t {
        let p = key(path, name);
        let mut mode = Mode {
            name: name.clone(),
            bindings: Vec::new(),
        };
        if let Some(mt) = get_table(c, mode_v, &p) {
            for (k, val) in mt {
                let p2 = key(&p, k);
                match k.as_str() {
                    "binding" => mode.bindings = parse_bindings(c, val, &p2),
                    _ => unknown_key(c, &p2, false),
                }
            }
        }
        modes.insert(name.clone(), mode);
    }
    if !modes.contains_key("main") {
        c.err(path, "Please specify 'main' mode");
    }
    modes
}

fn parse_bindings(c: &mut Ctx, v: &Value, path: &str) -> Vec<Binding> {
    let mut out: Vec<Binding> = Vec::new();
    let Some(t) = get_table(c, v, path) else {
        return out;
    };
    for (notation, cmds) in t {
        let p = key(path, notation);
        let hotkey = match keys::parse_hotkey(notation, c.preset, &c.key_overrides) {
            Ok(h) => h,
            Err(e) => {
                c.err(p, e);
                continue;
            }
        };
        let commands = parse_commands(c, cmds, &p);
        if out.iter().any(|b| b.hotkey == hotkey) {
            c.err(
                p,
                format!("'{}' Binding redeclaration", keys::describe_hotkey(&hotkey)),
            );
            out.retain(|b| b.hotkey != hotkey);
        }
        out.push(Binding {
            notation: notation.clone(),
            hotkey,
            commands,
        });
    }
    out
}

fn regex_value(c: &mut Ctx, v: &Value, path: &str) -> Option<String> {
    let s = get_str(c, v, path)?;
    match regex::RegexBuilder::new(s).case_insensitive(true).build() {
        Ok(_) => Some(s.to_string()),
        Err(e) => {
            c.err(path, format!("Can't parse '{s}' regex: {e}"));
            None
        }
    }
}

fn parse_on_window_detected(c: &mut Ctx, v: &Value, path: &str) -> Vec<WindowDetectedCallback> {
    let Value::Array(a) = v else {
        c.err(path, expected("Array", v));
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, e) in a.iter().enumerate() {
        let p = idx(path, i);
        let errors_before = c.errors.len();
        let mut cb = WindowDetectedCallback {
            app_id: None,
            app_name_regex_substring: None,
            window_title_regex_substring: None,
            workspace: None,
            during_startup: None,
            check_further_callbacks: false,
            run: Vec::new(),
            if_command: None,
        };
        let mut has_matcher = false;
        let mut has_run = false;
        if let Some(t) = get_table(c, e, &p) {
            for (k, val) in t {
                let p2 = key(&p, k);
                match k.as_str() {
                    "if" => match val {
                        Value::Table(m) => {
                            has_matcher = true;
                            for (mk, mv) in m {
                                let p3 = key(&p2, mk);
                                match mk.as_str() {
                                    "app-id" => cb.app_id = get_str(c, mv, &p3).map(str::to_string),
                                    "workspace" => {
                                        cb.workspace = get_str(c, mv, &p3).map(str::to_string)
                                    }
                                    "app-name-regex-substring" => {
                                        cb.app_name_regex_substring = regex_value(c, mv, &p3)
                                    }
                                    "window-title-regex-substring" => {
                                        cb.window_title_regex_substring = regex_value(c, mv, &p3)
                                    }
                                    "during-aerospace-startup" | "during-windoz-startup" => {
                                        cb.during_startup = get_bool(c, mv, &p3)
                                    }
                                    _ => unknown_key(c, &p3, false),
                                }
                            }
                        }
                        Value::String(s) => {
                            if exec_and_forget_script(s).is_some() {
                                c.err(p2, "exec-and-forget isn't allowed in 'if'");
                                continue;
                            }
                            match expr::parse(s) {
                                Ok(e) if e.is_empty() => {}
                                Ok(e) => {
                                    has_matcher = true;
                                    cb.if_command = Some(e);
                                }
                                Err(e) => c.err(p2, e.message),
                            }
                        }
                        other => c.err(p2, expected("String", other)),
                    },
                    "check-further-callbacks" => {
                        cb.check_further_callbacks = get_bool(c, val, &p2).unwrap_or(false)
                    }
                    "run" => {
                        has_run = true;
                        cb.run = parse_commands(c, val, &p2);
                    }
                    _ => unknown_key(c, &p2, false),
                }
            }
        } else {
            continue;
        }
        if !has_matcher && !cb.check_further_callbacks {
            c.err(
                p.clone(),
                "Omitting 'if' is error prone. You can use `if = 'true'` to preserve the previous behavior.\nBut heads up! You may have missed 'check-further-callbacks = true'",
            );
        }
        if !has_run {
            c.err(p.clone(), "'run' is mandatory key");
        }
        if c.errors.len() == errors_before {
            out.push(cb);
        }
    }
    out
}

fn parse_layout_preset_defs(c: &mut Ctx, v: &Value, path: &str, defs: &mut Vec<LayoutPreset>) {
    let Some(t) = get_table(c, v, path) else {
        return;
    };
    for (name, body) in t {
        let p = key(path, name);
        if name.is_empty() || name.chars().any(char::is_whitespace) || name.starts_with('-') {
            c.err(p, format!("Invalid layout preset name '{name}'"));
            continue;
        }
        let Some(bt) = get_table(c, body, &p) else {
            continue;
        };
        let existing = defs.iter().position(|d| &d.name == name);
        let mut kind_name: Option<&str> = None;
        let mut main_ratio: Option<f64> = None;
        let mut keep: Option<bool> = None;
        let mut ok = true;
        for (k, val) in bt {
            let p2 = key(&p, k);
            match k.as_str() {
                "kind" => match get_str(c, val, &p2) {
                    Some(s @ ("fullscreen" | "column" | "rows" | "master-stack")) => {
                        kind_name = Some(s)
                    }
                    Some(s) => {
                        c.err(p2, format!("Can't parse '{s}'.\nPossible values: (fullscreen|column|rows|master-stack)"));
                        ok = false;
                    }
                    None => ok = false,
                },
                "main-ratio" => {
                    let r = match val {
                        Value::Float(f) => Some(*f),
                        Value::Integer(i) => Some(*i as f64),
                        other => {
                            c.err(p2.clone(), expected("Double", other));
                            None
                        }
                    };
                    match r {
                        Some(r) if r > 0.0 && r < 1.0 => main_ratio = Some(r),
                        Some(r) => {
                            c.err(
                                p2,
                                format!("main-ratio must be between 0 and 1 (exclusive), got {r}"),
                            );
                            ok = false;
                        }
                        None => ok = false,
                    }
                }
                "keep-main-size-when-alone" => match get_bool(c, val, &p2) {
                    Some(b) => keep = Some(b),
                    None => ok = false,
                },
                _ => {
                    unknown_key(c, &p2, false);
                    ok = false;
                }
            }
        }
        if !ok {
            continue;
        }
        let base = existing.map(|i| defs[i].kind.clone());
        let kind = match (kind_name, &base) {
            (Some("fullscreen"), _) => PresetKind::Fullscreen,
            (Some("column"), _) => PresetKind::Column,
            (Some("rows"), _) => PresetKind::Rows,
            (
                Some(_),
                Some(PresetKind::MasterStack {
                    main_ratio,
                    keep_main_size_when_alone,
                }),
            ) => PresetKind::MasterStack {
                main_ratio: *main_ratio,
                keep_main_size_when_alone: *keep_main_size_when_alone,
            },
            (Some(_), _) => PresetKind::MasterStack {
                main_ratio: 0.6,
                keep_main_size_when_alone: false,
            },
            (None, Some(b)) => b.clone(),
            (None, None) => {
                c.err(p, "'kind' is mandatory key");
                continue;
            }
        };
        let kind = match kind {
            PresetKind::MasterStack {
                main_ratio: r,
                keep_main_size_when_alone: k,
            } => PresetKind::MasterStack {
                main_ratio: main_ratio.unwrap_or(r),
                keep_main_size_when_alone: keep.unwrap_or(k),
            },
            other => {
                if main_ratio.is_some() || keep.is_some() {
                    c.err(p, "'main-ratio' and 'keep-main-size-when-alone' are only valid for kind = 'master-stack'");
                    continue;
                }
                other
            }
        };
        let preset = LayoutPreset {
            name: name.clone(),
            kind,
        };
        match existing {
            Some(i) => defs[i] = preset,
            None => defs.push(preset),
        }
    }
}

fn parse_app_workspace_memory(c: &mut Ctx, v: &Value, path: &str) -> AppWorkspaceMemory {
    let mut m = AppWorkspaceMemory {
        enabled: false,
        roaming_apps: Vec::new(),
    };
    let Some(t) = get_table(c, v, path) else {
        return m;
    };
    for (k, val) in t {
        let p = key(path, k);
        match k.as_str() {
            "enabled" => m.enabled = get_bool(c, val, &p).unwrap_or(false),
            "roaming-apps" => m.roaming_apps = get_string_array(c, val, &p).unwrap_or_default(),
            _ => unknown_key(c, &p, false),
        }
    }
    m
}

// ---------------------------------------------------------------------------------------------

pub(crate) fn parse_config(src: &str) -> ParsedConfig {
    let mut config = Config::fallback();
    let mut c = Ctx {
        errors: Vec::new(),
        warnings: Vec::new(),
        preset: KeyMappingPreset::Qwerty,
        key_overrides: BTreeMap::new(),
        preset_names: Vec::new(),
    };
    let table: toml::Table = match src.parse::<toml::Table>() {
        Ok(t) => t,
        Err(e) => {
            c.err("", e.to_string().trim_end().to_string());
            return ParsedConfig {
                config,
                errors: c.errors,
                warnings: c.warnings,
            };
        }
    };

    // Pass 1: things other sections depend on.
    if let Some(v) = table.get("config-version") {
        match v {
            Value::Integer(i) if (1..=MAX_CONFIG_VERSION).contains(i) => {
                config.config_version = *i as u32
            }
            Value::Integer(_) => c.err(
                "config-version",
                format!("config-version must be in [1, {MAX_CONFIG_VERSION}] range"),
            ),
            other => c.err("config-version", expected("Int", other)),
        }
    }
    if let Some(v) = table.get("key-mapping") {
        parse_key_mapping(&mut c, v, "key-mapping");
        config.key_mapping_preset = c.preset;
        config.key_notation_to_key_code = c.key_overrides.clone();
    }
    if let Some(v) = table.get("layout-preset") {
        parse_layout_preset_defs(
            &mut c,
            v,
            "layout-preset",
            &mut config.layout_preset_definitions,
        );
    }
    c.preset_names = config
        .layout_preset_definitions
        .iter()
        .map(|p| p.name.clone())
        .collect();

    // Pass 2: everything, in file order.
    let mut saw_persistent = false;
    for (k, v) in &table {
        let p = k.as_str();
        match p {
            "config-version" | "key-mapping" | "layout-preset" => {}
            "after-login-command" => {
                if !matches!(v, Value::Array(a) if a.is_empty()) {
                    c.err(p, "after-login-command is deprecated since AeroSpace 0.19.0. https://github.com/nikitabobko/AeroSpace/issues/1482");
                }
            }
            "after-startup-command" => config.after_startup_command = parse_commands(&mut c, v, p),
            "on-focus-changed" => config.on_focus_changed = parse_commands(&mut c, v, p),
            "on-mode-changed" => config.on_mode_changed = parse_commands(&mut c, v, p),
            "on-focused-monitor-changed" => config.on_focused_monitor_changed = parse_commands(&mut c, v, p),
            "enable-normalization-flatten-containers" => {
                if let Some(b) = get_bool(&mut c, v, p) {
                    config.enable_normalization_flatten_containers = b;
                }
            }
            "enable-normalization-opposite-orientation-for-nested-containers" => {
                if let Some(b) = get_bool(&mut c, v, p) {
                    config.enable_normalization_opposite_orientation_for_nested_containers = b;
                }
            }
            "start-at-login" => {
                if let Some(b) = get_bool(&mut c, v, p) {
                    config.start_at_login = b;
                }
            }
            "auto-reload-config" => {
                if let Some(b) = get_bool(&mut c, v, p) {
                    config.auto_reload_config = b;
                }
            }
            "automatically-unhide-macos-hidden-apps" => {
                if let Some(b) = get_bool(&mut c, v, p) {
                    config.automatically_unhide_macos_hidden_apps = b;
                }
            }
            "accordion-padding" => {
                if let Some(n) = get_u32(&mut c, v, p) {
                    config.accordion_padding = n;
                }
            }
            "default-root-container-layout" => {
                if let Some(s) = get_str(&mut c, v, p) {
                    match s {
                        "tiles" | "list" => config.default_root_container_layout = ContainerLayout::Tiles,
                        "accordion" => config.default_root_container_layout = ContainerLayout::Accordion,
                        _ => c.err(p, format!("Can't parse layout '{s}'")),
                    }
                }
            }
            "default-root-container-orientation" => {
                if let Some(s) = get_str(&mut c, v, p) {
                    match s {
                        "horizontal" => config.default_root_container_orientation = DefaultOrientation::Horizontal,
                        "vertical" => config.default_root_container_orientation = DefaultOrientation::Vertical,
                        "auto" => config.default_root_container_orientation = DefaultOrientation::Auto,
                        _ => c.err(p, format!("Can't parse default container orientation '{s}'")),
                    }
                }
            }
            "persistent-workspaces" => {
                saw_persistent = true;
                if let Some(arr) = get_string_array(&mut c, v, p) {
                    let mut dedup: Vec<String> = Vec::new();
                    for w in &arr {
                        if !dedup.contains(w) {
                            dedup.push(w.clone());
                        }
                    }
                    if dedup.len() != arr.len() {
                        c.err(p, "Contains duplicated workspace names");
                    } else {
                        config.persistent_workspaces = arr;
                    }
                }
            }
            "exec-on-workspace-change" => {
                if let Some(arr) = get_string_array(&mut c, v, p) {
                    config.exec_on_workspace_change = arr;
                }
            }
            "exec" => config.exec = parse_exec(&mut c, v, p),
            "mode" => config.modes = parse_modes(&mut c, v, p),
            "gaps" => config.gaps = parse_gaps(&mut c, v, p),
            "focus-follows-mouse" => {
                if let Some(t) = get_table(&mut c, v, p) {
                    for (k2, val) in t {
                        let p2 = key(p, k2);
                        match k2.as_str() {
                            "enabled" => {
                                if let Some(b) = get_bool(&mut c, val, &p2) {
                                    config.focus_follows_mouse = b;
                                }
                            }
                            _ => unknown_key(&mut c, &p2, false),
                        }
                    }
                }
            }
            "workspace-to-monitor-force-assignment" => {
                config.workspace_to_monitor_force_assignment = parse_force_assignment(&mut c, v, p)
            }
            "on-window-detected" => config.on_window_detected = parse_on_window_detected(&mut c, v, p),
            // deprecated AeroSpace keys
            "non-empty-workspaces-root-containers-layout-on-startup" => {
                if get_str(&mut c, v, p).is_some_and(|s| s != "smart") {
                    c.err(p, "'non-empty-workspaces-root-containers-layout-on-startup' is deprecated. Please drop it from your config");
                }
            }
            "indent-for-nested-containers-with-the-same-orientation" => {
                c.err(p, "Deprecated. Please drop it from the config. See https://github.com/nikitabobko/AeroSpace/issues/96")
            }
            // windoz-only
            "layout-presets" => {
                if let Some(names) = get_string_array(&mut c, v, p) {
                    let mut list: Vec<LayoutPreset> = Vec::new();
                    let mut ok = true;
                    for (i, n) in names.iter().enumerate() {
                        let pi = idx(p, i);
                        if list.iter().any(|x| &x.name == n) {
                            c.err(pi, format!("Duplicated layout preset '{n}'"));
                            ok = false;
                        } else if let Some(def) = config.layout_preset_definitions.iter().find(|d| &d.name == n) {
                            list.push(def.clone());
                        } else {
                            let known = c.preset_names.join(", ");
                            c.err(pi, format!("Unknown layout preset '{n}'. Defined presets: {known}"));
                            ok = false;
                        }
                    }
                    if ok {
                        config.layout_presets = list;
                    }
                }
            }
            "remember-layout-presets" => {
                if let Some(b) = get_bool(&mut c, v, p) {
                    config.remember_layout_presets = b;
                }
            }
            "ignore-offscreen-windows" => {
                if let Some(b) = get_bool(&mut c, v, p) {
                    config.ignore_offscreen_windows = b;
                }
            }
            "restore-workspaces-on-startup" => {
                if let Some(b) = get_bool(&mut c, v, p) {
                    config.restore_workspaces_on_startup = b;
                }
            }
            "remember-monitor-setups" => {
                if let Some(b) = get_bool(&mut c, v, p) {
                    config.remember_monitor_setups = b;
                }
            }
            "show-mode-hud" => {
                if let Some(b) = get_bool(&mut c, v, p) {
                    config.show_mode_hud = b;
                }
            }
            "app-workspace-memory" => config.app_workspace_memory = parse_app_workspace_memory(&mut c, v, p),
            _ => unknown_key(&mut c, p, true),
        }
    }

    // When no layout-presets list is given, the cycle uses the (possibly overridden) built-ins.
    if !table.contains_key("layout-presets") {
        config.layout_presets = config
            .layout_preset_definitions
            .iter()
            .filter(|d| LayoutPreset::builtins().iter().any(|b| b.name == d.name))
            .cloned()
            .collect();
    }

    // The contract guarantees a "main" mode; AeroSpace reports its absence above.
    config
        .modes
        .entry("main".to_string())
        .or_insert_with(|| Mode {
            name: "main".into(),
            bindings: Vec::new(),
        });

    if config.config_version <= 1 {
        if saw_persistent {
            c.err(
                "persistent-workspaces",
                "This config option is only available since 'config-version = 2'",
            );
        }
        // config-version 1: persistent workspaces are inferred from the bindings + assignments.
        let mut inferred: Vec<String> = Vec::new();
        let mut add = |w: &str| {
            if !inferred.iter().any(|x| x == w) {
                inferred.push(w.to_string());
            }
        };
        for mode in config.modes.values() {
            for b in &mode.bindings {
                for cmd in &b.commands {
                    if let Command::Workspace {
                        target: WorkspaceTarget::Name(n),
                        ..
                    }
                    | Command::MoveNodeToWorkspace {
                        target: WorkspaceTarget::Name(n),
                        ..
                    } = cmd
                    {
                        add(n);
                    }
                }
            }
        }
        for w in config.workspace_to_monitor_force_assignment.keys() {
            add(w);
        }
        config.persistent_workspaces = inferred;
    }

    if config.enable_normalization_flatten_containers {
        let has_split = config
            .modes
            .values()
            .flat_map(|m| &m.bindings)
            .flat_map(|b| &b.commands)
            .any(|c| matches!(c, Command::Split { .. }));
        if has_split {
            c.err(
                "",
                "The config contains:\n1. usage of 'split' command\n2. enable-normalization-flatten-containers = true\nThese two settings don't play nicely together. 'split' command has no effect when enable-normalization-flatten-containers is disabled.\n\nMy recommendation: keep the normalizations enabled, and prefer 'join-with' over 'split'.",
            );
        }
    }

    if (config.config_version as i64) < MAX_CONFIG_VERSION {
        c.warnings.push(ConfigError {
            key_path: String::new(),
            message: format!(
                "The current 'config-version = {}' is outdated. Please consider migrating to 'config-version = {MAX_CONFIG_VERSION}'. See https://nikitabobko.github.io/AeroSpace/guide#config-version for the migration guide.",
                config.config_version
            ),
        });
    }

    ParsedConfig {
        config,
        errors: c.errors,
        warnings: c.warnings,
    }
}
