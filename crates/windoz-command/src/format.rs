//! `--format` / `echo` / `test` interpolation: `%{window-id}%{right-padding} | %{app-name}`.
//!
//! Tokenizer and column alignment ported from AeroSpace (MIT), `Sources/Common/util/StringEx.swift`
//! (`rawInterpolationTokens`) and `Sources/AppBundle/command/format.swift` / `formatToJson.swift`.

use std::collections::BTreeMap;

/// Known interpolation variables (see list-windows/list-workspaces/list-monitors/list-apps man
/// pages). Unknown names are a parse error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Var {
    WindowId,
    WindowTitle,
    WindowIsFullscreen,
    /// alias `window-layout` maps here too
    WindowParentContainerLayout,
    AppBundleId,
    AppName,
    AppPid,
    AppExecPath,
    AppBundlePath,
    Workspace,
    WorkspaceIsFocused,
    WorkspaceIsVisible,
    WorkspaceRootContainerLayout,
    MonitorId,
    MonitorAppkitNsscreenScreensId,
    MonitorName,
    MonitorIsMain,
    RightPadding,
    Newline,
    Tab,
}

impl Var {
    /// Every variable, in man page order.
    pub const ALL: [Var; 20] = [
        Var::WindowId,
        Var::WindowIsFullscreen,
        Var::WindowTitle,
        Var::WindowParentContainerLayout,
        Var::Workspace,
        Var::WorkspaceIsFocused,
        Var::WorkspaceIsVisible,
        Var::WorkspaceRootContainerLayout,
        Var::AppBundleId,
        Var::AppName,
        Var::AppPid,
        Var::AppExecPath,
        Var::AppBundlePath,
        Var::MonitorId,
        Var::MonitorAppkitNsscreenScreensId,
        Var::MonitorName,
        Var::MonitorIsMain,
        Var::RightPadding,
        Var::Newline,
        Var::Tab,
    ];

    /// Name as written inside `%{...}` and used as JSON key.
    pub fn name(self) -> &'static str {
        match self {
            Var::WindowId => "window-id",
            Var::WindowTitle => "window-title",
            Var::WindowIsFullscreen => "window-is-fullscreen",
            Var::WindowParentContainerLayout => "window-parent-container-layout",
            Var::AppBundleId => "app-bundle-id",
            Var::AppName => "app-name",
            Var::AppPid => "app-pid",
            Var::AppExecPath => "app-exec-path",
            Var::AppBundlePath => "app-bundle-path",
            Var::Workspace => "workspace",
            Var::WorkspaceIsFocused => "workspace-is-focused",
            Var::WorkspaceIsVisible => "workspace-is-visible",
            Var::WorkspaceRootContainerLayout => "workspace-root-container-layout",
            Var::MonitorId => "monitor-id",
            Var::MonitorAppkitNsscreenScreensId => "monitor-appkit-nsscreen-screens-id",
            Var::MonitorName => "monitor-name",
            Var::MonitorIsMain => "monitor-is-main",
            Var::RightPadding => "right-padding",
            Var::Newline => "newline",
            Var::Tab => "tab",
        }
    }

    /// Inverse of [`Var::name`], also accepting the `window-layout` alias.
    pub fn from_name(name: &str) -> Option<Var> {
        if name == "window-layout" {
            return Some(Var::WindowParentContainerLayout);
        }
        Var::ALL.iter().copied().find(|v| v.name() == name)
    }

    /// `right-padding`, `newline` and `tab` don't describe an object; everything else does.
    pub fn is_plain(self) -> bool {
        matches!(self, Var::RightPadding | Var::Newline | Var::Tab)
    }

    /// `(window-id|window-is-fullscreen|…)`, AeroSpace's "Possible values" list. `plain = false`
    /// leaves out right-padding/newline/tab (the `test` command's list).
    pub(crate) fn possible_values(plain: bool) -> String {
        let mut names: Vec<&str> = Var::ALL
            .iter()
            .filter(|v| plain || !v.is_plain())
            .map(|v| v.name())
            .collect();
        names.insert(3, "window-layout");
        format!("({})", names.join("|"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    Literal(String),
    Var(Var),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Template(pub Vec<Segment>);

/// A value for one variable. Strings render as-is, bools as `true`/`false`, numbers plainly.
/// JSON output uses the native type.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
}

impl Value {
    pub fn render(&self) -> String {
        match self {
            Value::Str(s) => s.clone(),
            Value::Int(i) => i.to_string(),
            Value::Bool(b) => b.to_string(),
        }
    }

    fn to_json(&self) -> String {
        match self {
            Value::Str(s) => json_string(s),
            Value::Int(i) => i.to_string(),
            Value::Bool(b) => b.to_string(),
        }
    }
}

/// Provides variable values for one output row (a window, workspace, monitor or app).
/// Returns `None` when the variable doesn't apply to this row kind (→ error "Unknown
/// interpolation variable for this command" at render time).
pub trait Row {
    fn get(&self, var: Var) -> Option<Value>;
}

/// Raw interpolation tokens, before variable names are resolved.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RawToken {
    Literal(String),
    Var(String),
}

/// Ported from AeroSpace (MIT), `Sources/Common/util/StringEx.swift` `rawInterpolationTokens`.
pub(crate) fn raw_tokens(src: &str) -> Result<Vec<RawToken>, String> {
    enum State {
        Literal(String),
        Percent(String),
        Var(String),
    }
    let mut state = State::Literal(String::new());
    let mut out = Vec::new();
    let mut chars: Vec<Option<char>> = src.chars().map(Some).collect();
    chars.push(None);
    for ch in chars {
        state = match (state, ch) {
            (State::Literal(lit), Some('%')) => State::Percent(lit),
            (State::Literal(mut lit), Some(c)) => {
                lit.push(c);
                State::Literal(lit)
            }
            (State::Literal(lit), None) => {
                out.push(RawToken::Literal(lit));
                State::Literal(String::new())
            }
            (State::Percent(lit), Some('{')) => {
                out.push(RawToken::Literal(lit));
                State::Var(String::new())
            }
            (State::Percent(mut lit), Some('%')) => {
                lit.push('%');
                State::Percent(lit)
            }
            (State::Percent(mut lit), Some(c)) => {
                lit.push('%');
                lit.push(c);
                State::Literal(lit)
            }
            (State::Percent(mut lit), None) => {
                lit.push('%');
                out.push(RawToken::Literal(lit));
                State::Literal(String::new())
            }
            (State::Var(name), Some('}')) => {
                out.push(RawToken::Var(name));
                State::Literal(String::new())
            }
            (State::Var(name), Some('{')) => {
                return Err(format!(
                    "Can't parse '{name}{{' inside interpolation (Open curly brace is invalid character)"
                ))
            }
            (State::Var(name), Some('%')) => {
                return Err(format!(
                    "Can't parse '{name}%' inside interpolation ('%' is disallowed character)"
                ))
            }
            (State::Var(mut name), Some(c)) => {
                name.push(c);
                State::Var(name)
            }
            (State::Var(_), None) => return Err("Unbalanced curly braces".to_string()),
        };
    }
    out.retain(|t| *t != RawToken::Literal(String::new()));
    Ok(out)
}

impl Template {
    pub fn parse(src: &str) -> Result<Template, String> {
        let mut segments: Vec<Segment> = Vec::new();
        for token in raw_tokens(src)? {
            match token {
                RawToken::Literal(lit) => match segments.last_mut() {
                    Some(Segment::Literal(prev)) => prev.push_str(&lit),
                    _ => segments.push(Segment::Literal(lit)),
                },
                RawToken::Var(name) => match Var::from_name(&name) {
                    Some(v) => segments.push(Segment::Var(v)),
                    None => {
                        return Err(format!(
                            "Can't parse '{name}'.\nPossible values: {}",
                            Var::possible_values(true)
                        ))
                    }
                },
            }
        }
        Ok(Template(segments))
    }

    /// Render rows as text lines, honoring `%{right-padding}` column alignment across rows.
    pub fn render_lines(&self, rows: &[&dyn Row]) -> Result<Vec<String>, String> {
        // Ported from AeroSpace (MIT), Sources/AppBundle/command/format.swift
        let mut table: Vec<Vec<(String, bool)>> = Vec::with_capacity(rows.len());
        for row in rows {
            let mut line: Vec<(String, bool)> = Vec::new();
            let mut cur = String::new();
            for seg in &self.0 {
                match seg {
                    Segment::Literal(lit) => cur.push_str(lit),
                    Segment::Var(Var::RightPadding) => line.push((std::mem::take(&mut cur), true)),
                    Segment::Var(Var::Newline) => cur.push('\n'),
                    Segment::Var(Var::Tab) => cur.push('\t'),
                    Segment::Var(v) => match row.get(*v) {
                        Some(value) => cur.push_str(&value.render()),
                        None => return Err(unknown_for_command(*v)),
                    },
                }
            }
            line.push((cur, false));
            table.push(line);
        }
        let columns = table.first().map(|l| l.len()).unwrap_or(0);
        let mut widths = vec![0usize; columns];
        for line in &table {
            for (i, (cell, _)) in line.iter().enumerate() {
                widths[i] = widths[i].max(cell.chars().count());
            }
        }
        Ok(table
            .into_iter()
            .map(|line| {
                let mut out = String::new();
                for (i, (cell, pad)) in line.into_iter().enumerate() {
                    let len = cell.chars().count();
                    out.push_str(&cell);
                    if pad {
                        out.extend(std::iter::repeat_n(' ', widths[i].saturating_sub(len)));
                    }
                }
                out
            })
            .collect())
    }

    /// Render rows as a pretty JSON array of objects keyed by `Var::name` (literal segments and
    /// padding ignored), matching AeroSpace `--json` output. Like AeroSpace, `%{newline}` and
    /// `%{tab}` do appear as keys (`"newline" : "\n"`); `window-layout` is keyed by its canonical
    /// name `window-parent-container-layout`.
    pub fn render_json(&self, rows: &[&dyn Row]) -> Result<String, String> {
        let mut objects: Vec<BTreeMap<&'static str, Value>> = Vec::with_capacity(rows.len());
        for row in rows {
            let mut obj = BTreeMap::new();
            for seg in &self.0 {
                if let Segment::Var(v) = seg {
                    let plain = match v {
                        Var::RightPadding => continue,
                        Var::Newline => Some(Value::Str("\n".into())),
                        Var::Tab => Some(Value::Str("\t".into())),
                        _ => None,
                    };
                    if let Some(value) = plain {
                        obj.insert(v.name(), value);
                        continue;
                    }
                    match row.get(*v) {
                        Some(value) => {
                            obj.insert(v.name(), value);
                        }
                        None => return Err(unknown_for_command(*v)),
                    }
                }
            }
            objects.push(obj);
        }
        Ok(pretty_json_array(&objects))
    }

    /// Variables referenced by this template, in order, deduplicated.
    pub fn vars(&self) -> Vec<Var> {
        let mut out: Vec<Var> = Vec::new();
        for seg in &self.0 {
            if let Segment::Var(v) = seg {
                if !out.contains(v) {
                    out.push(*v);
                }
            }
        }
        out
    }

    /// AeroSpace's `--json` restriction: only variables and spaces in `--format`, no padding.
    pub fn json_compatibility_error(&self) -> Option<String> {
        for seg in &self.0 {
            match seg {
                Segment::Var(Var::RightPadding) => return Some(
                    "%{right-padding} interpolation variable is not allowed when --json is used"
                        .to_string(),
                ),
                Segment::Var(_) => {}
                Segment::Literal(lit) => {
                    if lit.chars().any(|c| c != ' ') {
                        return Some(
                            "Only interpolation variables and spaces are allowed in '--format' when '--json' is used"
                                .to_string(),
                        );
                    }
                }
            }
        }
        None
    }

    /// Default `--format` of each list command (from the man pages).
    pub fn default_list_windows() -> Template {
        Template(vec![
            Segment::Var(Var::WindowId),
            Segment::Var(Var::RightPadding),
            Segment::Literal(" | ".into()),
            Segment::Var(Var::AppName),
            Segment::Var(Var::RightPadding),
            Segment::Literal(" | ".into()),
            Segment::Var(Var::WindowTitle),
        ])
    }
    pub fn default_list_workspaces() -> Template {
        Template(vec![Segment::Var(Var::Workspace)])
    }
    pub fn default_list_monitors() -> Template {
        Template(vec![
            Segment::Var(Var::MonitorId),
            Segment::Var(Var::RightPadding),
            Segment::Literal(" | ".into()),
            Segment::Var(Var::MonitorName),
        ])
    }
    pub fn default_list_apps() -> Template {
        Template(vec![
            Segment::Var(Var::AppPid),
            Segment::Var(Var::RightPadding),
            Segment::Literal(" | ".into()),
            Segment::Var(Var::AppBundleId),
            Segment::Var(Var::RightPadding),
            Segment::Literal(" | ".into()),
            Segment::Var(Var::AppName),
        ])
    }
}

fn unknown_for_command(v: Var) -> String {
    format!(
        "Unknown interpolation variable '{}' for this command",
        v.name()
    )
}

/// JSON string literal. Like Swift's `JSONEncoder` with `.withoutEscapingSlashes`.
pub fn json_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| format!("\"{}\"", s.replace('"', "\\\"")))
}

/// Pretty-print like Swift's `JSONEncoder` with `[.prettyPrinted, .sortedKeys]`: 2-space indent
/// and `"key" : value`.
fn pretty_json_array(objects: &[BTreeMap<&'static str, Value>]) -> String {
    if objects.is_empty() {
        return "[\n\n]".to_string();
    }
    let mut out = String::from("[\n");
    for (i, obj) in objects.iter().enumerate() {
        if obj.is_empty() {
            out.push_str("  {\n\n  }");
        } else {
            out.push_str("  {\n");
            let n = obj.len();
            for (j, (k, v)) in obj.iter().enumerate() {
                out.push_str("    ");
                out.push_str(&json_string(k));
                out.push_str(" : ");
                out.push_str(&v.to_json());
                if j + 1 < n {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str("  }");
        }
        if i + 1 < objects.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push(']');
    out
}

/// Pretty-print an arbitrary `serde_json::Value` in the same Swift-compatible style
/// (used by `config --get --json`).
pub fn pretty_json(value: &serde_json::Value) -> String {
    fn go(v: &serde_json::Value, indent: usize, out: &mut String) {
        let pad = "  ".repeat(indent);
        let pad_in = "  ".repeat(indent + 1);
        match v {
            serde_json::Value::Array(a) => {
                if a.is_empty() {
                    out.push_str("[\n\n");
                    out.push_str(&pad);
                    out.push(']');
                    return;
                }
                out.push_str("[\n");
                for (i, x) in a.iter().enumerate() {
                    out.push_str(&pad_in);
                    go(x, indent + 1, out);
                    if i + 1 < a.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&pad);
                out.push(']');
            }
            serde_json::Value::Object(m) => {
                if m.is_empty() {
                    out.push_str("{\n\n");
                    out.push_str(&pad);
                    out.push('}');
                    return;
                }
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                out.push_str("{\n");
                for (i, k) in keys.iter().enumerate() {
                    out.push_str(&pad_in);
                    out.push_str(&json_string(k));
                    out.push_str(" : ");
                    go(&m[*k], indent + 1, out);
                    if i + 1 < keys.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                out.push_str(&pad);
                out.push('}');
            }
            serde_json::Value::String(s) => out.push_str(&json_string(s)),
            other => out.push_str(&other.to_string()),
        }
    }
    let mut out = String::new();
    go(value, 0, &mut out);
    out
}
