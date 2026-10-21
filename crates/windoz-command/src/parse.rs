//! Argument parsing for every AeroSpace 0.21.3 command (plus windoz-only `layout-preset`).
//!
//! The flag/positional machinery and the per-command validation rules and messages are ported
//! from AeroSpace (MIT), `Sources/Common/cmdArgs/*`. Copyright © 2023 Nikita Bobko.

use windoz_types::{Direction, VolumeAction, WindowId};

use crate::ast::*;
use crate::format::{raw_tokens, RawToken, Template, Var};

/// Parse error. `message` should read like AeroSpace's (e.g. "Unknown argument '--foo'"),
/// and `usage` is the command's USAGE text when known (printed after the message).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub usage: Option<String>,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(u) = &self.usage {
            write!(f, "\n{u}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ParseError {}

/// Parse already-split argv (as received from the CLI): `["workspace", "--wrap-around", "next"]`.
/// `-h`/`--help` is NOT an error: callers check `is_help_request` first.
pub fn parse_args(args: &[String]) -> Result<Command, ParseError> {
    let Some(name) = args.first() else {
        return Err(ParseError {
            message: "Can't parse empty string command".into(),
            usage: None,
        });
    };
    let rest = &args[1..];
    let Some(canonical) = canonical_name(name) else {
        return Err(ParseError {
            message: format!("Unrecognized subcommand '{name}'"),
            usage: None,
        });
    };
    if canonical == "exec-and-forget" {
        let script = rest.join(" ");
        if script.trim().is_empty() {
            return Err(ParseError {
                message: join_errors(&["Argument '<bash-script>' is mandatory".to_string()]),
                usage: usage(Some(canonical)),
            });
        }
        return Ok(Command::ExecAndForget { script });
    }
    parse_command(name, canonical, rest).map_err(|message| ParseError {
        message,
        usage: usage(Some(canonical)),
    })
}

/// Parse one command string as written in the config: `"move-node-to-workspace A"`,
/// `"exec-and-forget ~/x.sh save"` (everything after `exec-and-forget ` is the raw script).
///
/// Compound strings (`"move-node-to-workspace 1; workspace 1"`, `"a && b"`, pipes) are valid in
/// AeroSpace configs; they come back as `Command::Eval { stdin: false, expr: Some(<string>) }`
/// so the caller can run them through `expr::parse`. An explicit `eval` is rejected, like
/// AeroSpace ("nested evals are forbidden").
pub fn parse_command_string(s: &str) -> Result<Command, ParseError> {
    if let Some(script) = exec_and_forget_script(s) {
        return Ok(Command::ExecAndForget { script });
    }
    match crate::expr::parse(s)? {
        crate::expr::Expr::Command(c) => Ok(c),
        e if e.is_empty() => Err(ParseError {
            message: "Can't parse empty string command".into(),
            usage: None,
        }),
        _ => Ok(Command::Eval {
            stdin: false,
            expr: Some(s.trim().to_string()),
        }),
    }
}

/// `Some(script)` when `s` is an `exec-and-forget` command string: the text after
/// `exec-and-forget ` verbatim (one separating whitespace character removed).
pub fn exec_and_forget_script(s: &str) -> Option<String> {
    let t = s.trim_start();
    let rest = t.strip_prefix("exec-and-forget")?;
    if rest.is_empty() {
        return Some(String::new());
    }
    let mut chars = rest.chars();
    let first = chars.next()?;
    if !first.is_whitespace() {
        return None;
    }
    Some(chars.as_str().to_string())
}

/// Shell-like word splitting used by config command strings: whitespace separated, single and
/// double quotes, backslash escapes.
pub fn split_words(s: &str) -> Result<Vec<String>, ParseError> {
    Ok(crate::expr::lex(s, false)?
        .into_iter()
        .filter_map(|t| match t {
            crate::expr::Tok::Word(w) => Some(w),
            _ => None,
        })
        .collect())
}

/// True when argv asks for help (`-h` / `--help` anywhere after the command name, or empty argv).
pub fn is_help_request(args: &[String]) -> bool {
    let Some(first) = args.first() else {
        return true;
    };
    if first == "-h" || first == "--help" {
        return true;
    }
    if canonical_name(first) == Some("exec-and-forget") {
        return false;
    }
    for a in &args[1..] {
        if a == "--" {
            break;
        }
        if a == "-h" || a == "--help" {
            return true;
        }
    }
    false
}

/// USAGE text for a command name (from the man page synopsis), or the top-level help for `None`.
pub fn usage(command_name: Option<&str>) -> Option<String> {
    match command_name {
        None => Some(top_level_help()),
        Some(name) => {
            let canonical = canonical_name(name)?;
            USAGES
                .iter()
                .find(|(n, _)| *n == canonical)
                .map(|(_, u)| u.to_string())
        }
    }
}

/// Every command name the parser accepts, canonical names first, then deprecated aliases.
pub const COMMAND_NAMES: &[&str] = &[
    "balance-sizes",
    "close",
    "close-all-windows-but-current",
    "config",
    "debug-windows",
    "echo",
    "enable",
    "eval",
    "exec-and-forget",
    "false",
    "flatten-workspace-tree",
    "focus",
    "focus-back-and-forth",
    "focus-monitor",
    "fullscreen",
    "join-with",
    "layout",
    "layout-preset",
    "list-apps",
    "list-exec-env-vars",
    "list-modes",
    "list-monitors",
    "list-windows",
    "list-workspaces",
    "macos-native-fullscreen",
    "macos-native-minimize",
    "mode",
    "move",
    "move-mouse",
    "move-node-to-monitor",
    "move-node-to-workspace",
    "move-workspace-to-monitor",
    "reload-config",
    "resize",
    "run-callback",
    "split",
    "subscribe",
    "summon-workspace",
    "swap",
    "test",
    "test-not",
    "trigger-binding",
    "true",
    "volume",
    "workspace",
    "workspace-back-and-forth",
    // deprecated aliases
    "move-through",
    "move-workspace-to-display",
];

fn canonical_name(name: &str) -> Option<&'static str> {
    match name {
        "move-through" => Some("move"),
        "move-workspace-to-display" => Some("move-workspace-to-monitor"),
        _ => COMMAND_NAMES.iter().copied().find(|n| *n == name),
    }
}

// ---------------------------------------------------------------------------------------------
// Shared value parsers (public: core/config reuse them)

/// AeroSpace's workspace name rules (`Sources/Common/model/WorkspaceName.swift`).
pub fn parse_workspace_name(raw: &str) -> Result<String, String> {
    const RESERVED: &[&str] = &[
        "focused",
        "non-focused",
        "visible",
        "invisible",
        "non-visible",
        "active",
        "non-active",
        "inactive",
        "back-and-forth",
        "back_and_forth",
        "previous",
        "prev",
        "next",
        "monitor",
        "workspace",
        "monitors",
        "workspaces",
        "all",
        "none",
        "mouse",
        "target",
    ];
    if RESERVED.contains(&raw) {
        return Err(format!("'{raw}' is a reserved workspace name"));
    }
    if raw.is_empty() {
        return Err("Empty workspace name is forbidden".into());
    }
    if raw.contains(',') {
        return Err("Workspace names are not allowed to contain comma".into());
    }
    if raw.starts_with('_') {
        return Err("Workspace names starting with underscore are reserved for future use".into());
    }
    if raw.starts_with('-') {
        return Err("Workspace names starting with dash are disallowed".into());
    }
    if raw.chars().any(char::is_whitespace) {
        return Err("Whitespace characters are forbidden in workspace names".into());
    }
    Ok(raw.to_string())
}

/// Monitor pattern (`main`, `secondary`, 1-based number, case-insensitive regex).
/// Ported from AeroSpace (MIT), `Sources/Common/model/MonitorDescription.swift`.
pub fn parse_monitor_pattern(raw: &str) -> Result<MonitorPattern, String> {
    if let Ok(n) = raw.parse::<i64>() {
        return if n >= 1 && n <= u32::MAX as i64 {
            Ok(MonitorPattern::Number(n as u32))
        } else {
            Err(
                "Monitor sequence numbers uses 1-based indexing. Values less than 1 are illegal"
                    .into(),
            )
        };
    }
    match raw {
        "main" => Ok(MonitorPattern::Main),
        "secondary" => Ok(MonitorPattern::Secondary),
        "" => Err("Empty string is an illegal monitor description".into()),
        _ => {
            regex::RegexBuilder::new(raw)
                .case_insensitive(true)
                .build()
                .map_err(|e| format!("Can't parse '{raw}' regex: {e}"))?;
            Ok(MonitorPattern::Regex(raw.to_string()))
        }
    }
}

/// Join error lines like AeroSpace's `joinErrors`: `ERROR: ` prefix, continuation lines indented.
pub(crate) fn join_errors(errors: &[String]) -> String {
    errors
        .iter()
        .map(|e| {
            e.split('\n')
                .enumerate()
                .map(|(i, line)| {
                    if i == 0 {
                        format!("ERROR: {line}")
                    } else {
                        format!("       {line}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_enum<T: Copy>(raw: &str, table: &[(&str, T)]) -> Result<T, String> {
    table
        .iter()
        .find(|(n, _)| *n == raw)
        .map(|(_, v)| *v)
        .ok_or_else(|| {
            format!(
                "Can't parse '{raw}'.\nPossible values: ({})",
                table.iter().map(|(n, _)| *n).collect::<Vec<_>>().join("|")
            )
        })
}

const DIRECTIONS: &[(&str, Direction)] = &[
    ("left", Direction::Left),
    ("down", Direction::Down),
    ("up", Direction::Up),
    ("right", Direction::Right),
];

#[derive(Clone, Copy)]
enum CardOrDfs {
    Dir(Direction),
    Dfs(DfsDirection),
}

const CARD_OR_DFS: &[(&str, CardOrDfs)] = &[
    ("left", CardOrDfs::Dir(Direction::Left)),
    ("down", CardOrDfs::Dir(Direction::Down)),
    ("up", CardOrDfs::Dir(Direction::Up)),
    ("right", CardOrDfs::Dir(Direction::Right)),
    ("dfs-next", CardOrDfs::Dfs(DfsDirection::DfsNext)),
    ("dfs-prev", CardOrDfs::Dfs(DfsDirection::DfsPrev)),
];

// ---------------------------------------------------------------------------------------------
// Generic flag/positional machinery (ported from AeroSpace parseSpecificCmdArgs)

#[derive(Clone, Copy)]
enum F {
    /// `--flag`
    Bool,
    /// `--flag <value>`
    Val(&'static str),
    /// `--flag [no]`
    OptNo,
    /// `--flag <value>...` (all following non-flag args)
    Multi(&'static str),
}

#[derive(Debug, Clone)]
enum FV {
    Bool,
    Val(String),
    OptNo(bool),
    Multi(Vec<String>),
}

#[derive(Debug, Clone)]
struct Pos {
    v: String,
    group: usize,
    /// this item is the first `--` separator
    dd: bool,
    after_dd: bool,
}

struct A {
    flags: Vec<(&'static str, FV)>,
    pos: Vec<Pos>,
    idx: usize,
    errors: Vec<String>,
    help: bool,
}

fn is_dash_flag(s: &str) -> bool {
    s != "--" && s != "-" && s.starts_with('-')
}

fn is_negative_number(s: &str) -> bool {
    let mut c = s.chars();
    c.next() == Some('-') && c.next().is_some_and(|d| d.is_ascii_digit())
}

fn tokenize(args: &[String], spec: &[(&'static str, F)], allow_negative_numbers: bool) -> A {
    let mut a = A {
        flags: Vec::new(),
        pos: Vec::new(),
        idx: 0,
        errors: Vec::new(),
        help: false,
    };
    let mut i = 0;
    let mut positional_only = false;
    let mut group = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if !positional_only && (arg == "-h" || arg == "--help") {
            a.help = true;
            return a;
        }
        if !positional_only
            && is_dash_flag(arg)
            && !(allow_negative_numbers && is_negative_number(arg))
        {
            let Some((name, kind)) = spec.iter().find(|(n, _)| *n == arg).copied() else {
                a.errors.push(format!("Unknown flag '{arg}'"));
                break;
            };
            i += 1;
            if a.flags.iter().any(|(n, _)| *n == name) {
                a.errors.push(format!("Duplicated option '{arg}'"));
            }
            let value = match kind {
                F::Bool => Some(FV::Bool),
                F::Val(placeholder) => match args.get(i) {
                    Some(v) if !is_dash_flag(v) => {
                        i += 1;
                        Some(FV::Val(v.clone()))
                    }
                    _ => {
                        a.errors
                            .push(format!("'{arg}' must be followed by '{placeholder}'"));
                        None
                    }
                },
                F::OptNo => {
                    if args.get(i).map(String::as_str) == Some("no") {
                        i += 1;
                        Some(FV::OptNo(false))
                    } else {
                        Some(FV::OptNo(true))
                    }
                }
                F::Multi(placeholder) => {
                    let mut vals = Vec::new();
                    while let Some(v) = args.get(i) {
                        if is_dash_flag(v) {
                            break;
                        }
                        vals.push(v.clone());
                        i += 1;
                    }
                    if vals.is_empty() {
                        a.errors.push(format!("{placeholder} is mandatory"));
                        None
                    } else {
                        Some(FV::Multi(vals))
                    }
                }
            };
            if let Some(v) = value {
                a.flags.retain(|(n, _)| *n != name);
                a.flags.push((name, v));
            }
            group += 1;
        } else {
            let is_first_dd = arg == "--" && !positional_only;
            a.pos.push(Pos {
                v: arg.to_string(),
                group,
                dd: is_first_dd,
                after_dd: positional_only,
            });
            if is_first_dd {
                positional_only = true;
            }
            i += 1;
        }
    }
    a
}

impl A {
    fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|(n, _)| *n == name)
    }
    fn get(&self, name: &str) -> Option<&FV> {
        self.flags.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
    }
    fn b(&self, name: &str) -> bool {
        self.has(name)
    }
    fn v(&self, name: &str) -> Option<String> {
        match self.get(name) {
            Some(FV::Val(v)) => Some(v.clone()),
            _ => None,
        }
    }
    fn n(&self, name: &str) -> Option<bool> {
        match self.get(name) {
            Some(FV::OptNo(v)) => Some(*v),
            _ => None,
        }
    }
    fn m(&self, name: &str) -> Vec<String> {
        match self.get(name) {
            Some(FV::Multi(v)) => v.clone(),
            _ => Vec::new(),
        }
    }

    /// Value of a flag parsed with `f`; parse failures become errors.
    fn v_parsed<T>(&mut self, name: &str, f: impl Fn(&str) -> Result<T, String>) -> Option<T> {
        let raw = self.v(name)?;
        match f(&raw) {
            Ok(v) => Some(v),
            Err(e) => {
                self.errors
                    .push(format!("Failed to parse '{raw}' CLI argument: {e}"));
                None
            }
        }
    }

    fn window_id(&mut self) -> Option<WindowId> {
        self.v_parsed("--window-id", parse_u32)
    }

    fn workspace_flag(&mut self) -> Option<String> {
        self.v_parsed("--workspace", parse_workspace_name)
    }

    fn peek(&self) -> Option<&Pos> {
        self.pos.get(self.idx)
    }

    /// Consume a leading `--` separator (commands whose synopsis has `[--]`).
    fn dd(&mut self) -> bool {
        if self.peek().is_some_and(|p| p.dd) {
            self.idx += 1;
            true
        } else {
            false
        }
    }

    fn next(&mut self) -> Option<Pos> {
        let p = self.pos.get(self.idx).cloned();
        if p.is_some() {
            self.idx += 1;
        }
        p
    }

    fn mandatory(&mut self, placeholder: &str) -> Option<Pos> {
        let p = self.next();
        if p.is_none() {
            self.errors
                .push(format!("Argument '{placeholder}' is mandatory"));
        }
        p
    }

    /// All consecutive positionals not interrupted by a flag (AeroSpace `nonFlagArgs`).
    fn group(&mut self) -> Vec<Pos> {
        let Some(first) = self.peek() else {
            return Vec::new();
        };
        let g = first.group;
        let mut out = Vec::new();
        while let Some(p) = self.peek() {
            if p.group != g {
                break;
            }
            out.push(p.clone());
            self.idx += 1;
        }
        out
    }

    fn rest(&mut self) -> Vec<Pos> {
        let out = self.pos[self.idx..].to_vec();
        self.idx = self.pos.len();
        out
    }

    fn conflicts(&mut self, sets: &[&[&str]]) {
        for set in sets {
            let mut present: Vec<&str> = set.iter().copied().filter(|f| self.has(f)).collect();
            if present.len() > 1 {
                present.sort();
                self.errors
                    .push(format!("Conflicting options: {}", present.join(", ")));
                break;
            }
        }
    }

    /// Report leftovers, then all accumulated errors (joined AeroSpace-style).
    fn finish(&mut self) -> Result<(), String> {
        if let Some(p) = self.peek().cloned() {
            self.errors.push(format!("Unknown argument '{}'", p.v));
            self.idx = self.pos.len();
        }
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(join_errors(&self.errors))
        }
    }

    fn pos_parsed<T>(
        &mut self,
        p: Option<Pos>,
        f: impl Fn(&str) -> Result<T, String>,
    ) -> Option<T> {
        let p = p?;
        match f(&p.v) {
            Ok(v) => Some(v),
            Err(e) => {
                self.errors.push(e);
                None
            }
        }
    }
}

fn parse_u32(s: &str) -> Result<u32, String> {
    s.parse::<u32>()
        .map_err(|_| format!("Can't convert '{s}' to UInt32"))
}

/// `fail(msg)` unless `ok`. AeroSpace's post-parse `filter`s return the bare message.
fn ensure(ok: bool, msg: impl Into<String>) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(msg.into())
    }
}

fn output_opts(a: &mut A) -> OutputOpts {
    let format = a.v("--format");
    if let Some(f) = &format {
        if let Err(e) = Template::parse(f) {
            a.errors
                .push(format!("Failed to parse <output-format>. {e}"));
        }
    }
    OutputOpts {
        format,
        count: a.b("--count"),
        json: a.b("--json"),
    }
}

fn check_json_format(output: &OutputOpts) -> Result<(), String> {
    if output.json {
        if let Some(f) = &output.format {
            if let Ok(t) = Template::parse(f) {
                if let Some(e) = t.json_compatibility_error() {
                    return Err(e);
                }
            }
        }
    }
    Ok(())
}

fn on_off(raw: &str) -> Result<OnOffToggle, String> {
    match raw {
        "on" => Ok(OnOffToggle::On),
        "off" => Ok(OnOffToggle::Off),
        _ => Err(format!("Can't parse '{raw}'. Possible values: on|off")),
    }
}

const MONITOR_TARGET_PLACEHOLDER: &str = "(left|down|up|right|next|prev|<monitor-pattern>)";
const WORKSPACE_TARGET_PLACEHOLDER: &str = "(<workspace-name>|next|prev)";

fn monitor_target(a: &mut A) -> Option<MonitorTarget> {
    let Some(first) = a.peek().cloned() else {
        a.errors.push(format!(
            "Argument '{MONITOR_TARGET_PLACEHOLDER}' is mandatory"
        ));
        return None;
    };
    if !first.after_dd {
        let t = match first.v.as_str() {
            "next" => Some(MonitorTarget::NextPrev(NextPrev::Next)),
            "prev" => Some(MonitorTarget::NextPrev(NextPrev::Prev)),
            "left" => Some(MonitorTarget::Direction(Direction::Left)),
            "down" => Some(MonitorTarget::Direction(Direction::Down)),
            "up" => Some(MonitorTarget::Direction(Direction::Up)),
            "right" => Some(MonitorTarget::Direction(Direction::Right)),
            _ => None,
        };
        if let Some(t) = t {
            a.idx += 1;
            return Some(t);
        }
    }
    let mut patterns = Vec::new();
    for p in a.group() {
        match parse_monitor_pattern(&p.v) {
            Ok(x) => patterns.push(x),
            Err(e) => {
                a.errors.push(e);
                return None;
            }
        }
    }
    Some(MonitorTarget::Patterns(patterns))
}

fn workspace_target(a: &mut A) -> Option<WorkspaceTarget> {
    let p = a.mandatory(WORKSPACE_TARGET_PLACEHOLDER)?;
    match (p.v.as_str(), p.after_dd) {
        ("next", false) => Some(WorkspaceTarget::NextPrev(NextPrev::Next)),
        ("prev", false) => Some(WorkspaceTarget::NextPrev(NextPrev::Prev)),
        (name, _) => match parse_workspace_name(name) {
            Ok(n) => Some(WorkspaceTarget::Name(n)),
            Err(e) => {
                a.errors.push(e);
                None
            }
        },
    }
}

/// Shorthand: build the argv parser for a command and run its body.
macro_rules! spec {
    ($($name:literal => $kind:expr),* $(,)?) => {
        &[$(($name, $kind)),*]
    };
}

fn parse_command(name: &str, canonical: &'static str, args: &[String]) -> Result<Command, String> {
    let resize = canonical == "resize";
    let s: &[(&'static str, F)] = match canonical {
        "balance-sizes" | "flatten-workspace-tree" => spec!["--workspace" => F::Val("<workspace>")],
        "close" => {
            spec!["--quit-if-last-window" => F::Bool, "--window-id" => F::Val("<window-id>")]
        }
        "close-all-windows-but-current" => spec!["--quit-if-last-window" => F::Bool],
        "config" => spec![
            "--json" => F::Bool, "--keys" => F::Bool, "--major-keys" => F::Bool,
            "--all-keys" => F::Bool, "--config-path" => F::Bool, "--get" => F::Val("<name>"),
        ],
        "debug-windows" | "macos-native-minimize" | "join-with" | "split" => {
            spec!["--window-id" => F::Val("<window-id>")]
        }
        "echo" => spec!["--stderr" => F::Bool, "--window-id" => F::Val("<window-id>")],
        "enable" => spec!["--fail-if-noop" => F::Bool],
        "eval" => spec!["--stdin" => F::Bool],
        "focus" => spec![
            "--ignore-floating" => F::Bool, "--window-id" => F::Val("<window-id>"),
            "--dfs-index" => F::Val("<dfs-index>"), "--boundaries" => F::Val("<boundary>"),
            "--boundaries-action" => F::Val("<action>"), "--fail-if-fullscreen" => F::Bool,
            "--fail-if-macos-native-fullscreen" => F::Bool, "--wrap-around" => F::Bool,
        ],
        "focus-monitor" => spec!["--wrap-around" => F::Bool],
        "fullscreen" => spec![
            "--no-outer-gaps" => F::Bool, "--fail-if-noop" => F::Bool, "--window-id" => F::Val("<window-id>"),
        ],
        "layout" => spec![
            "--window-id" => F::Val("<window-id>"), "--workspace" => F::Val("<workspace>"),
            "--root" => F::Bool, "--fail-if-noop" => F::Bool,
        ],
        "layout-preset" => {
            spec!["--cycle" => F::Bool, "--forget" => F::Bool, "--workspace" => F::Val("<workspace>")]
        }
        "list-apps" => spec![
            "--macos-native-hidden" => F::OptNo, "--format" => F::Val("<output-format>"),
            "--count" => F::Bool, "--json" => F::Bool,
        ],
        "list-modes" => spec!["--count" => F::Bool, "--current" => F::Bool, "--json" => F::Bool],
        "list-monitors" => spec![
            "--focused" => F::OptNo, "--mouse" => F::OptNo, "--format" => F::Val("<output-format>"),
            "--count" => F::Bool, "--json" => F::Bool,
        ],
        "list-windows" => spec![
            "--all" => F::Bool, "--focused" => F::Bool, "--monitor" => F::Multi("<monitor>..."),
            "--workspace" => F::Multi("<workspace>..."), "--pid" => F::Val("<pid>"),
            "--app-bundle-id" => F::Val("<app-bundle-id>"), "--format" => F::Val("<output-format>"),
            "--count" => F::Bool, "--json" => F::Bool,
        ],
        "list-workspaces" => spec![
            "--focused" => F::Bool, "--all" => F::Bool, "--visible" => F::OptNo, "--empty" => F::OptNo,
            "--monitor" => F::Multi("<monitor>..."), "--format" => F::Val("<output-format>"),
            "--count" => F::Bool, "--json" => F::Bool,
        ],
        "macos-native-fullscreen" => {
            spec!["--fail-if-noop" => F::Bool, "--window-id" => F::Val("<window-id>")]
        }
        "move" => spec![
            "--window-id" => F::Val("<window-id>"), "--boundaries" => F::Val("<boundary>"),
            "--boundaries-action" => F::Val("<action>"), "--fail-if-fullscreen" => F::Bool,
            "--fail-if-macos-native-fullscreen" => F::Bool,
        ],
        "move-mouse" | "summon-workspace" => spec!["--fail-if-noop" => F::Bool],
        "move-node-to-monitor" => spec![
            "--wrap-around" => F::Bool, "--window-id" => F::Val("<window-id>"),
            "--focus-follows-window" => F::Bool, "--fail-if-noop" => F::Bool,
        ],
        "move-node-to-workspace" => spec![
            "--wrap-around" => F::Bool, "--fail-if-noop" => F::Bool, "--window-id" => F::Val("<window-id>"),
            "--focus-follows-window" => F::Bool, "--stdin" => F::Bool, "--no-stdin" => F::Bool,
        ],
        "move-workspace-to-monitor" => {
            spec!["--wrap-around" => F::Bool, "--workspace" => F::Val("<workspace>")]
        }
        "reload-config" => {
            spec!["--no-gui" => F::Bool, "--dry-run" => F::Bool, "--warnings-as-errors" => F::Bool]
        }
        "resize" => spec!["--window-id" => F::Val("<window-id>")],
        "run-callback" => {
            spec!["--for-every-window" => F::Bool, "--window-id" => F::Val("<window-id>")]
        }
        "subscribe" => spec!["--all" => F::Bool, "--no-send-initial" => F::Bool],
        "swap" => {
            spec!["--swap-focus" => F::Bool, "--wrap-around" => F::Bool, "--window-id" => F::Val("<window-id>")]
        }
        "trigger-binding" => spec!["--mode" => F::Val("<mode-id>")],
        "volume" => spec!["--no-gui" => F::Bool],
        "workspace" => spec![
            "--auto-back-and-forth" => F::Bool, "--wrap-around" => F::Bool, "--fail-if-noop" => F::Bool,
            "--stdin" => F::Bool, "--no-stdin" => F::Bool,
        ],
        _ => &[],
    };
    // Compatibility: `list-windows --app-id` is the deprecated name of `--app-bundle-id`.
    let owned: Vec<String>;
    let args = if canonical == "list-windows" {
        owned = args
            .iter()
            .map(|x| {
                if x == "--app-id" {
                    "--app-bundle-id".to_string()
                } else {
                    x.clone()
                }
            })
            .collect();
        &owned[..]
    } else {
        args
    };
    let mut a = tokenize(args, s, resize);
    if a.help {
        return Err("Help was requested (-h|--help)".into());
    }
    if !a.errors.is_empty() {
        // Flag-level errors (unknown flag, missing value) stop parsing, like AeroSpace.
        return Err(join_errors(&a.errors));
    }
    match canonical {
        "balance-sizes" => {
            let workspace = a.workspace_flag();
            a.finish()?;
            Ok(Command::BalanceSizes { workspace })
        }
        "flatten-workspace-tree" => {
            let workspace = a.workspace_flag();
            a.finish()?;
            Ok(Command::FlattenWorkspaceTree { workspace })
        }
        "close" => {
            let window_id = a.window_id();
            a.finish()?;
            Ok(Command::Close {
                quit_if_last_window: a.b("--quit-if-last-window"),
                window_id,
            })
        }
        "close-all-windows-but-current" => {
            a.finish()?;
            Ok(Command::CloseAllWindowsButCurrent {
                quit_if_last_window: a.b("--quit-if-last-window"),
            })
        }
        "config" => {
            a.finish()?;
            let get = a.v("--get");
            let mut modes = Vec::new();
            if get.is_some() {
                modes.push("--get");
            }
            for f in ["--major-keys", "--all-keys", "--config-path"] {
                if a.b(f) {
                    modes.push(f);
                }
            }
            match modes.len() {
                0 => return Err(
                    "Mandatory flag is not specified (--get|--major-keys|--all-keys|--config-path)"
                        .into(),
                ),
                1 => {}
                _ => {
                    return Err(format!(
                        "Conflicting flags are specified: {}",
                        modes.join(", ")
                    ))
                }
            }
            ensure(
                !a.b("--keys") || get.is_some(),
                "--keys flag requires --get flag",
            )?;
            ensure(
                !a.b("--json") || get.is_some(),
                "--json flag requires --get flag",
            )?;
            Ok(Command::Config(match get {
                Some(name) => ConfigQuery::Get {
                    name,
                    json: a.b("--json"),
                    keys: a.b("--keys"),
                },
                None if a.b("--major-keys") => ConfigQuery::MajorKeys,
                None if a.b("--all-keys") => ConfigQuery::AllKeys,
                None => ConfigQuery::ConfigPath,
            }))
        }
        "debug-windows" => {
            let window_id = a.window_id();
            a.finish()?;
            Ok(Command::DebugWindows { window_id })
        }
        "echo" => {
            let window_id = a.window_id();
            match a.peek().cloned() {
                Some(p) if p.dd => {
                    a.idx += 1;
                }
                Some(p) => a.errors.push(format!("Expected: --. Got: '{}'", p.v)),
                None => a.errors.push("Argument '--' is mandatory".into()),
            }
            let strings: Vec<String> = a.rest().into_iter().map(|p| p.v).collect();
            if strings.is_empty() {
                a.errors.push("Argument '<string>' is mandatory".into());
            }
            for s in &strings {
                if let Err(e) = Template::parse(s) {
                    a.errors.push(e);
                    break;
                }
            }
            a.finish()?;
            Ok(Command::Echo {
                stderr: a.b("--stderr"),
                window_id,
                strings,
            })
        }
        "enable" => {
            let p = a.mandatory("(on|off|toggle)");
            let mode = a.pos_parsed(p, |v| {
                parse_enum(
                    v,
                    &[
                        ("on", OnOffToggle::On),
                        ("off", OnOffToggle::Off),
                        ("toggle", OnOffToggle::Toggle),
                    ],
                )
            });
            a.finish()?;
            let mode = mode.ok_or("Argument '(on|off|toggle)' is mandatory")?;
            let fail_if_noop = a.b("--fail-if-noop");
            ensure(
                !(mode == OnOffToggle::Toggle && fail_if_noop),
                "--fail-if-noop is incompatible with 'toggle' argument",
            )?;
            Ok(Command::Enable { mode, fail_if_noop })
        }
        "eval" => {
            a.dd();
            let p = a.mandatory("<aerospace-shell-expr>");
            a.finish()?;
            if let Some(p) = &p {
                // Validate the expression now so syntax errors surface at parse time.
                crate::expr::parse(&p.v).map_err(|e| e.message)?;
            }
            Ok(Command::Eval {
                stdin: a.b("--stdin"),
                expr: p.map(|p| p.v),
            })
        }
        "false" => a.finish().map(|_| Command::False),
        "true" => a.finish().map(|_| Command::True),
        "focus-back-and-forth" => a.finish().map(|_| Command::FocusBackAndForth),
        "workspace-back-and-forth" => a.finish().map(|_| Command::WorkspaceBackAndForth),
        "list-exec-env-vars" => a.finish().map(|_| Command::ListExecEnvVars),
        "focus" => parse_focus(a),
        "focus-monitor" => {
            a.dd();
            let target = monitor_target(&mut a);
            a.finish()?;
            let target = target.ok_or("Missing monitor target")?;
            let wrap_around = a.b("--wrap-around");
            ensure(
                !(wrap_around && matches!(target, MonitorTarget::Patterns(_))),
                "--wrap-around is incompatible with <monitor-pattern> argument",
            )?;
            Ok(Command::FocusMonitor {
                target,
                wrap_around,
            })
        }
        "fullscreen" => {
            let window_id = a.window_id();
            let p = a.next();
            let mode = match p {
                None => Some(OnOffToggle::Toggle),
                p => a.pos_parsed(p, on_off),
            };
            a.finish()?;
            let mode = mode.unwrap_or(OnOffToggle::Toggle);
            let no_outer_gaps = a.b("--no-outer-gaps");
            let fail_if_noop = a.b("--fail-if-noop");
            ensure(
                !(mode == OnOffToggle::Off && no_outer_gaps),
                "--no-outer-gaps is incompatible with 'off' argument",
            )?;
            ensure(
                !fail_if_noop || mode != OnOffToggle::Toggle,
                "--fail-if-noop requires 'on' or 'off' argument",
            )?;
            Ok(Command::Fullscreen {
                mode,
                window_id,
                no_outer_gaps,
                fail_if_noop,
            })
        }
        "join-with" => {
            let window_id = a.window_id();
            let p = a.mandatory("(left|down|up|right)");
            let direction = a.pos_parsed(p, |v| parse_enum(v, DIRECTIONS));
            a.finish()?;
            Ok(Command::JoinWith {
                direction: direction.ok_or("Missing direction")?,
                window_id,
            })
        }
        "layout" => parse_layout(a),
        "layout-preset" => {
            let workspace = a.workspace_flag();
            let name_pos = a.next();
            let name = a.pos_parsed(name_pos, |v| {
                if v.is_empty() || v.chars().any(char::is_whitespace) {
                    Err(format!("Invalid layout preset name '{v}'"))
                } else {
                    Ok(v.to_string())
                }
            });
            a.finish()?;
            let cycle = a.b("--cycle");
            let forget = a.b("--forget");
            let count = name.is_some() as u8 + cycle as u8 + forget as u8;
            ensure(
                count > 0,
                "Mandatory argument is missing. <preset-name>, --cycle or --forget is required",
            )?;
            ensure(
                count == 1,
                "<preset-name>, --cycle and --forget are mutually exclusive",
            )?;
            let arg = match name {
                Some(n) => LayoutPresetArg::Name(n),
                None if cycle => LayoutPresetArg::Cycle,
                None => LayoutPresetArg::Forget,
            };
            Ok(Command::LayoutPreset { arg, workspace })
        }
        "list-apps" => {
            let output = output_opts(&mut a);
            a.conflicts(&[&["--count", "--format"], &["--count", "--json"]]);
            a.finish()?;
            check_json_format(&output)?;
            Ok(Command::ListApps {
                macos_native_hidden: a.n("--macos-native-hidden"),
                output,
            })
        }
        "list-modes" => {
            a.conflicts(&[&["--count", "--current"], &["--count", "--json"]]);
            a.finish()?;
            Ok(Command::ListModes {
                current: a.b("--current"),
                count: a.b("--count"),
                json: a.b("--json"),
            })
        }
        "list-monitors" => {
            let output = output_opts(&mut a);
            a.conflicts(&[&["--count", "--format"], &["--count", "--json"]]);
            a.finish()?;
            check_json_format(&output)?;
            Ok(Command::ListMonitors {
                focused: a.n("--focused"),
                mouse: a.n("--mouse"),
                output,
            })
        }
        "list-windows" => parse_list_windows(a),
        "list-workspaces" => parse_list_workspaces(a),
        "macos-native-fullscreen" => {
            let window_id = a.window_id();
            let p = a.next();
            let mode = match p {
                None => Some(OnOffToggle::Toggle),
                p => a.pos_parsed(p, on_off),
            };
            a.finish()?;
            let mode = mode.unwrap_or(OnOffToggle::Toggle);
            let fail_if_noop = a.b("--fail-if-noop");
            ensure(
                !fail_if_noop || mode != OnOffToggle::Toggle,
                "--fail-if-noop requires 'on' or 'off' argument",
            )?;
            Ok(Command::MacosNativeFullscreen {
                mode,
                window_id,
                fail_if_noop,
            })
        }
        "macos-native-minimize" => {
            let window_id = a.window_id();
            a.finish()?;
            Ok(Command::MacosNativeMinimize { window_id })
        }
        "mode" => {
            a.dd();
            let p = a.mandatory("<binding-mode>");
            a.finish()?;
            Ok(Command::Mode {
                name: p.map(|p| p.v).unwrap_or_default(),
            })
        }
        "move" => {
            let window_id = a.window_id();
            let boundaries = a.v_parsed("--boundaries", |v| {
                parse_enum(
                    v,
                    &[
                        ("workspace", Boundaries::Workspace),
                        (
                            "all-monitors-outer-frame",
                            Boundaries::AllMonitorsOuterFrame,
                        ),
                    ],
                )
            });
            let action = a.v_parsed("--boundaries-action", |v| {
                parse_enum(
                    v,
                    &[
                        ("stop", MoveBoundariesAction::Stop),
                        ("fail", MoveBoundariesAction::Fail),
                        (
                            "create-implicit-container",
                            MoveBoundariesAction::CreateImplicitContainer,
                        ),
                    ],
                )
            });
            let p = a.mandatory("(left|down|up|right)");
            let direction = a.pos_parsed(p, |v| parse_enum(v, DIRECTIONS));
            a.finish()?;
            Ok(Command::Move {
                direction: direction.ok_or("Missing direction")?,
                window_id,
                boundaries: boundaries.unwrap_or(Boundaries::Workspace),
                boundaries_action: action.unwrap_or(MoveBoundariesAction::CreateImplicitContainer),
                fail_if_fullscreen: a.b("--fail-if-fullscreen"),
                fail_if_macos_native_fullscreen: a.b("--fail-if-macos-native-fullscreen"),
            })
        }
        "move-mouse" => {
            let p = a.mandatory("<mouse-position>");
            let position = a.pos_parsed(p, |v| {
                parse_enum(
                    v,
                    &[
                        ("monitor-lazy-center", MousePosition::MonitorLazyCenter),
                        ("monitor-force-center", MousePosition::MonitorForceCenter),
                        ("window-lazy-center", MousePosition::WindowLazyCenter),
                        ("window-force-center", MousePosition::WindowForceCenter),
                    ],
                )
            });
            a.finish()?;
            let position = position.ok_or("Missing mouse position")?;
            let fail_if_noop = a.b("--fail-if-noop");
            ensure(
                !fail_if_noop
                    || matches!(
                        position,
                        MousePosition::WindowLazyCenter | MousePosition::MonitorLazyCenter
                    ),
                "--fail-if-noop is only compatible with window-lazy-center or monitor-lazy-center",
            )?;
            Ok(Command::MoveMouse {
                position,
                fail_if_noop,
            })
        }
        "move-node-to-monitor" => {
            let window_id = a.window_id();
            a.dd();
            let target = monitor_target(&mut a);
            a.finish()?;
            let target = target.ok_or("Missing monitor target")?;
            let wrap_around = a.b("--wrap-around");
            let fail_if_noop = a.b("--fail-if-noop");
            let is_patterns = matches!(target, MonitorTarget::Patterns(_));
            ensure(
                !wrap_around || !is_patterns,
                "--wrap-around is incompatible with <monitor-pattern> argument",
            )?;
            ensure(
                !fail_if_noop || is_patterns,
                "--fail-if-noop is incompatible with (left|down|up|right|next|prev)",
            )?;
            Ok(Command::MoveNodeToMonitor {
                target,
                window_id,
                focus_follows_window: a.b("--focus-follows-window"),
                wrap_around,
                fail_if_noop,
            })
        }
        "move-node-to-workspace" => {
            let window_id = a.window_id();
            a.dd();
            let target = workspace_target(&mut a);
            a.conflicts(&[&["--stdin", "--no-stdin"]]);
            a.finish()?;
            let target = target.ok_or("Missing workspace target")?;
            let relative = matches!(target, WorkspaceTarget::NextPrev(_));
            let wrap_around = a.b("--wrap-around");
            let fail_if_noop = a.b("--fail-if-noop");
            ensure(
                !wrap_around || relative,
                "--wrap-around requires using (next|prev) argument",
            )?;
            ensure(
                !(fail_if_noop && relative),
                "--fail-if-noop is incompatible with (next|prev)",
            )?;
            ensure(
                !(window_id.is_some() && relative),
                "--window-id is incompatible with (next|prev)",
            )?;
            ensure(
                !(a.b("--stdin") || a.b("--no-stdin")) || relative,
                "--stdin and --no-stdin require using (next|prev) argument",
            )?;
            Ok(Command::MoveNodeToWorkspace {
                target,
                window_id,
                focus_follows_window: a.b("--focus-follows-window"),
                wrap_around,
                fail_if_noop,
                stdin: a.b("--stdin"),
            })
        }
        "move-workspace-to-monitor" => {
            let workspace = a.workspace_flag();
            a.dd();
            let target = monitor_target(&mut a);
            a.finish()?;
            let target = target.ok_or("Missing monitor target")?;
            let wrap_around = a.b("--wrap-around");
            // The deprecated `move-workspace-to-display` alias skipped this check in AeroSpace.
            if name != "move-workspace-to-display" {
                ensure(
                    !(wrap_around && matches!(target, MonitorTarget::Patterns(_))),
                    "--wrap-around is incompatible with <monitor-pattern> argument",
                )?;
            }
            Ok(Command::MoveWorkspaceToMonitor {
                workspace,
                target,
                wrap_around,
            })
        }
        "reload-config" => {
            a.finish()?;
            Ok(Command::ReloadConfig {
                no_gui: a.b("--no-gui"),
                dry_run: a.b("--dry-run"),
                warnings_as_errors: a.b("--warnings-as-errors"),
            })
        }
        "resize" => {
            let window_id = a.window_id();
            let p = a.mandatory("(smart|smart-opposite|width|height)");
            let dimension = a.pos_parsed(p, |v| {
                parse_enum(
                    v,
                    &[
                        ("width", ResizeDimension::Width),
                        ("height", ResizeDimension::Height),
                        ("smart", ResizeDimension::Smart),
                        ("smart-opposite", ResizeDimension::SmartOpposite),
                    ],
                )
            });
            let p = a.mandatory("[+|-]<number>");
            let amount = a.pos_parsed(p, |v| {
                let digits = v
                    .strip_prefix('+')
                    .or_else(|| v.strip_prefix('-'))
                    .unwrap_or(v);
                let n: u64 = digits
                    .parse()
                    .map_err(|_| "<number> argument must be a number".to_string())?;
                let n = n as f64;
                Ok(if v.starts_with('+') {
                    ResizeAmount::Add(n)
                } else if v.starts_with('-') {
                    ResizeAmount::Subtract(n)
                } else {
                    ResizeAmount::Set(n)
                })
            });
            a.finish()?;
            Ok(Command::Resize {
                dimension: dimension.ok_or("Missing dimension")?,
                amount: amount.ok_or("Missing amount")?,
                window_id,
            })
        }
        "run-callback" => {
            let window_id = a.window_id();
            let p = a.mandatory("<callback>");
            #[derive(Clone, Copy, PartialEq)]
            enum Cb {
                Wd,
                Fc,
                Fmc,
            }
            let cb = a.pos_parsed(p, |v| {
                parse_enum(
                    v,
                    &[
                        ("on-window-detected", Cb::Wd),
                        ("on-focus-changed", Cb::Fc),
                        ("on-focused-monitor-changed", Cb::Fmc),
                    ],
                )
            });
            a.conflicts(&[&["--for-every-window", "--window-id"]]);
            a.finish()?;
            let cb = cb.ok_or("Missing callback")?;
            let for_every_window = a.b("--for-every-window");
            ensure(
                !for_every_window || cb == Cb::Wd,
                "--for-every-window is only allowed with 'on-window-detected'",
            )?;
            ensure(
                window_id.is_none() || cb == Cb::Wd,
                "--window-id is only allowed with 'on-window-detected'",
            )?;
            Ok(Command::RunCallback(match cb {
                Cb::Wd => CallbackName::OnWindowDetected {
                    for_every_window,
                    window_id,
                },
                Cb::Fc => CallbackName::OnFocusChanged,
                Cb::Fmc => CallbackName::OnFocusedMonitorChanged,
            }))
        }
        "split" => {
            let window_id = a.window_id();
            let p = a.mandatory("(horizontal|vertical|opposite)");
            let arg = a.pos_parsed(p, |v| {
                parse_enum(
                    v,
                    &[
                        ("horizontal", SplitArg::Horizontal),
                        ("vertical", SplitArg::Vertical),
                        ("opposite", SplitArg::Opposite),
                    ],
                )
            });
            a.finish()?;
            Ok(Command::Split {
                arg: arg.ok_or("Missing split argument")?,
                window_id,
            })
        }
        "subscribe" => {
            let table: Vec<(&str, SubscribeEvent)> =
                SubscribeEvent::ALL.iter().map(|e| (e.name(), *e)).collect();
            let mut events: Vec<SubscribeEvent> = Vec::new();
            for p in a.group() {
                match parse_enum(&p.v, &table) {
                    Ok(e) => {
                        if events.contains(&e) {
                            a.errors.push(format!("Duplicate event '{}'", p.v));
                            break;
                        }
                        events.push(e);
                    }
                    Err(e) => {
                        a.errors.push(e);
                        break;
                    }
                }
            }
            a.finish()?;
            let all = a.b("--all");
            ensure(
                all || !events.is_empty(),
                "Either --all or at least one <event> must be specified",
            )?;
            ensure(
                !all || events.is_empty(),
                "--all conflicts with specifying individual events",
            )?;
            if all {
                events = SubscribeEvent::ALL.to_vec();
            }
            Ok(Command::Subscribe {
                all,
                no_send_initial: a.b("--no-send-initial"),
                events,
            })
        }
        "summon-workspace" => {
            a.dd();
            let p = a.mandatory("<workspace>");
            let ws = a.pos_parsed(p, parse_workspace_name);
            a.finish()?;
            Ok(Command::SummonWorkspace {
                name: ws.ok_or("Missing workspace")?,
                fail_if_noop: a.b("--fail-if-noop"),
            })
        }
        "swap" => {
            let window_id = a.window_id();
            let p = a.mandatory("(left|down|up|right|dfs-next|dfs-prev)");
            let t = a.pos_parsed(p, |v| parse_enum(v, CARD_OR_DFS));
            a.finish()?;
            let target = match t.ok_or("Missing swap target")? {
                CardOrDfs::Dir(d) => SwapTarget::Direction(d),
                CardOrDfs::Dfs(d) => SwapTarget::Dfs(d),
            };
            Ok(Command::Swap {
                target,
                window_id,
                swap_focus: a.b("--swap-focus"),
                wrap_around: a.b("--wrap-around"),
            })
        }
        "test" | "test-not" => parse_test(a, canonical == "test-not"),
        "trigger-binding" => {
            a.dd();
            let p = a.mandatory("<binding>");
            a.finish()?;
            let mode = a.v("--mode").ok_or("--mode flag is mandatory")?;
            Ok(Command::TriggerBinding {
                mode,
                binding: p.map(|p| p.v).unwrap_or_default(),
            })
        }
        "volume" => {
            let action = match a.next() {
                None => {
                    a.errors.push(
                        "Argument '(up|down|mute-toggle|mute-on|mute-off|set)' is mandatory".into(),
                    );
                    None
                }
                Some(p) => match p.v.as_str() {
                    "up" => Some(VolumeAction::Up),
                    "down" => Some(VolumeAction::Down),
                    "mute-toggle" => Some(VolumeAction::MuteToggle),
                    "mute-on" => Some(VolumeAction::MuteOn),
                    "mute-off" => Some(VolumeAction::MuteOff),
                    "set" => match a.next() {
                        None => {
                            a.errors
                                .push("set argument must be followed by <number>".into());
                            None
                        }
                        Some(n) => match n.v.parse::<i64>() {
                            Err(_) => {
                                a.errors.push(format!("Can't parse number '{}'", n.v));
                                None
                            }
                            Ok(x) if !(0..=100).contains(&x) => {
                                a.errors.push(format!("{x} must be in range from 0 to 100"));
                                None
                            }
                            Ok(x) => Some(VolumeAction::Set(x as u8)),
                        },
                    },
                    other => {
                        a.errors.push(format!(
                            "Unknown argument '{other}'. Possible values: (up|down|mute-toggle|mute-on|mute-off|set)"
                        ));
                        None
                    }
                },
            };
            a.finish()?;
            Ok(Command::Volume {
                action: action.ok_or("Missing volume action")?,
                no_gui: a.b("--no-gui"),
            })
        }
        "workspace" => {
            a.dd();
            let target = workspace_target(&mut a);
            a.conflicts(&[&["--stdin", "--no-stdin"]]);
            a.finish()?;
            let target = target.ok_or("Missing workspace target")?;
            let relative = matches!(target, WorkspaceTarget::NextPrev(_));
            let wrap_around = a.b("--wrap-around");
            let auto_back_and_forth = a.b("--auto-back-and-forth");
            let fail_if_noop = a.b("--fail-if-noop");
            ensure(
                !wrap_around || relative,
                "--wrap-around requires using (next|prev) argument",
            )?;
            ensure(
                !(auto_back_and_forth && relative),
                "--auto-back-and-forth is incompatible with (next|prev)",
            )?;
            ensure(
                !(fail_if_noop && relative),
                "--fail-if-noop is incompatible with (next|prev)",
            )?;
            ensure(
                !(auto_back_and_forth && fail_if_noop),
                "--fail-if-noop is incompatible with --auto-back-and-forth",
            )?;
            ensure(
                !(a.b("--stdin") || a.b("--no-stdin")) || relative,
                "--stdin and --no-stdin require using (next|prev) argument",
            )?;
            Ok(Command::Workspace {
                target,
                auto_back_and_forth,
                fail_if_noop,
                wrap_around,
                stdin: a.b("--stdin"),
            })
        }
        other => Err(format!("Unrecognized subcommand '{other}'")),
    }
}

fn parse_focus(mut a: A) -> Result<Command, String> {
    let window_id = a.window_id();
    let dfs_index = a.v_parsed("--dfs-index", parse_u32);
    let boundaries = a.v_parsed("--boundaries", |v| {
        parse_enum(
            v,
            &[
                ("workspace", Boundaries::Workspace),
                (
                    "all-monitors-outer-frame",
                    Boundaries::AllMonitorsOuterFrame,
                ),
            ],
        )
    });
    let action = a.v_parsed("--boundaries-action", |v| {
        parse_enum(
            v,
            &[
                ("stop", FocusBoundariesAction::Stop),
                ("fail", FocusBoundariesAction::Fail),
                (
                    "wrap-around-the-workspace",
                    FocusBoundariesAction::WrapAroundTheWorkspace,
                ),
                (
                    "wrap-around-all-monitors",
                    FocusBoundariesAction::WrapAroundAllMonitors,
                ),
            ],
        )
    });
    let p = a.next();
    let direction = a.pos_parsed(p.clone(), |v| parse_enum(v, CARD_OR_DFS));
    a.conflicts(&[
        &["--wrap-around", "--boundaries-action"],
        &["--wrap-around", "--boundaries"],
    ]);
    a.finish()?;
    let wrap_around = a.b("--wrap-around");
    let boundaries = boundaries.unwrap_or(Boundaries::Workspace);
    let boundaries_action = if wrap_around {
        FocusBoundariesAction::WrapAroundTheWorkspace
    } else {
        action.unwrap_or(FocusBoundariesAction::Stop)
    };
    ensure(
        !(boundaries == Boundaries::Workspace
            && boundaries_action == FocusBoundariesAction::WrapAroundAllMonitors),
        "workspace and wrap-around-all-monitors is an invalid combination of values",
    )?;
    ensure(
        direction.is_some() || window_id.is_some() || dfs_index.is_some(),
        "Mandatory argument is missing. (left|down|up|right|dfs-next|dfs-prev), --window-id or --dfs-index is required",
    )?;
    let only = |flag: &str, a: &A| a.flags.len() == 1 && a.has(flag) && p.is_none();
    ensure(
        window_id.is_none() || only("--window-id", &a),
        "--window-id is incompatible with other options",
    )?;
    ensure(
        dfs_index.is_none() || only("--dfs-index", &a),
        "--dfs-index is incompatible with other options",
    )?;
    let fail_if_fullscreen = a.b("--fail-if-fullscreen");
    let fail_if_macos_native_fullscreen = a.b("--fail-if-macos-native-fullscreen");
    let target = match (direction, window_id, dfs_index) {
        (Some(CardOrDfs::Dir(d)), _, _) => FocusTarget::Direction(d),
        (Some(CardOrDfs::Dfs(d)), _, _) => FocusTarget::Dfs(d),
        (None, Some(w), _) => FocusTarget::WindowId(w),
        (None, None, Some(i)) => FocusTarget::DfsIndex(i),
        (None, None, None) => return Err("Missing focus target".into()),
    };
    ensure(
        !(fail_if_fullscreen || fail_if_macos_native_fullscreen) || matches!(target, FocusTarget::Direction(_)),
        "--fail-if-fullscreen/--fail-if-macos-native-fullscreen require using (left|down|up|right) argument",
    )?;
    ensure(
        !matches!(target, FocusTarget::Dfs(_)) || boundaries == Boundaries::Workspace,
        "(dfs-next|dfs-prev) only supports --boundaries workspace",
    )?;
    Ok(Command::Focus {
        target,
        ignore_floating: a.b("--ignore-floating"),
        boundaries,
        boundaries_action,
        fail_if_fullscreen,
        fail_if_macos_native_fullscreen,
    })
}

const LAYOUT_ARGS: &[(&str, LayoutArg)] = &[
    ("accordion", LayoutArg::Accordion),
    ("tiles", LayoutArg::Tiles),
    ("horizontal", LayoutArg::Horizontal),
    ("vertical", LayoutArg::Vertical),
    ("h_accordion", LayoutArg::HAccordion),
    ("v_accordion", LayoutArg::VAccordion),
    ("h_tiles", LayoutArg::HTiles),
    ("v_tiles", LayoutArg::VTiles),
    ("tiling", LayoutArg::Tiling),
    ("floating", LayoutArg::Floating),
    // windoz-only
    ("master_stack", LayoutArg::MasterStack),
    ("h_master_stack", LayoutArg::MasterStack),
    // deprecated AeroSpace spellings
    ("list", LayoutArg::Tiles),
    ("h_list", LayoutArg::HTiles),
    ("v_list", LayoutArg::VTiles),
];

fn parse_layout(mut a: A) -> Result<Command, String> {
    let window_id = a.window_id();
    let workspace = a.workspace_flag();
    let group = a.group();
    let mut targets = Vec::new();
    if group.is_empty() {
        a.errors.push(
            "Argument '(accordion|tiles|horizontal|vertical|h_accordion|v_accordion|h_tiles|v_tiles|tiling|floating|master_stack)' is mandatory"
                .into(),
        );
    }
    for p in &group {
        match LAYOUT_ARGS.iter().find(|(n, _)| *n == p.v) {
            Some((_, l)) => targets.push(*l),
            None => {
                a.errors.push(format!(
                    "Can't parse '{}'\nPossible values: (accordion|tiles|horizontal|vertical|h_accordion|v_accordion|h_tiles|v_tiles|tiling|floating|master_stack)",
                    p.v
                ));
                break;
            }
        }
    }
    a.conflicts(&[&["--window-id", "--workspace"]]);
    a.finish()?;
    let root = a.b("--root");
    let fail_if_noop = a.b("--fail-if-noop");
    ensure(
        !root
            || targets
                .iter()
                .all(|t| !matches!(t, LayoutArg::Tiling | LayoutArg::Floating)),
        "layout command: --root and tiling|floating are incompatible",
    )?;
    ensure(
        workspace.is_none() || root,
        "--workspace flag requires using an explicit --root flag",
    )?;
    ensure(
        !fail_if_noop || targets.len() == 1,
        "--fail-if-noop allows only one <target-layout> argument",
    )?;
    Ok(Command::Layout {
        targets,
        window_id,
        workspace,
        root,
        fail_if_noop,
    })
}

fn monitor_filters(a: &mut A, raw: Vec<String>) -> Vec<MonitorFilter> {
    let mut out = Vec::new();
    for m in raw {
        let f = match m.as_str() {
            "mouse" => MonitorFilter::Mouse,
            "all" => MonitorFilter::All,
            "focused" => MonitorFilter::Focused,
            other => match other.parse::<u32>() {
                Ok(n) if n >= 1 => MonitorFilter::Id(n),
                _ => {
                    a.errors.push(format!(
                        "Can't parse monitor ID '{other}'. <monitor> possible values: (<monitor-id>|focused|mouse|all)"
                    ));
                    return out;
                }
            },
        };
        out.push(f);
    }
    out
}

fn parse_list_windows(mut a: A) -> Result<Command, String> {
    let monitors_raw = a.m("--monitor");
    let monitors = monitor_filters(&mut a, monitors_raw);
    let mut workspaces = Vec::new();
    for w in a.m("--workspace") {
        match w.as_str() {
            "visible" => workspaces.push(WorkspaceFilter::Visible),
            "focused" => workspaces.push(WorkspaceFilter::Focused),
            other => match parse_workspace_name(other) {
                Ok(n) => workspaces.push(WorkspaceFilter::Name(n)),
                Err(e) => {
                    a.errors.push(e);
                    break;
                }
            },
        }
    }
    let pid = a.v_parsed("--pid", |v| {
        v.parse::<i32>()
            .map_err(|_| "Can't convert to Int32".to_string())
    });
    let output = output_opts(&mut a);
    a.conflicts(&[
        &["--all", "--focused", "--workspace"],
        &["--all", "--focused", "--monitor"],
        &["--count", "--format"],
        &["--count", "--json"],
    ]);
    a.finish()?;
    let all = a.b("--all");
    let focused = a.b("--focused");
    let app_bundle_id = a.v("--app-bundle-id");
    let has_filters =
        !monitors.is_empty() || !workspaces.is_empty() || pid.is_some() || app_bundle_id.is_some();
    ensure(
        focused || all || !monitors.is_empty() || !workspaces.is_empty(),
        "Mandatory option is not specified (--focused|--all|--monitor|--workspace)",
    )?;
    ensure(
        !all || !has_filters,
        "--all conflicts with \"filtering\" flags. Please use '--monitor all' instead of '--all' alias",
    )?;
    ensure(
        !focused || !has_filters,
        "--focused conflicts with other \"filtering\" flags",
    )?;
    check_json_format(&output)?;
    Ok(Command::ListWindows {
        focused,
        monitors: if all {
            vec![MonitorFilter::All]
        } else {
            monitors
        },
        workspaces,
        pid,
        app_bundle_id,
        output,
    })
}

fn parse_list_workspaces(mut a: A) -> Result<Command, String> {
    let monitors_raw = a.m("--monitor");
    let monitors = monitor_filters(&mut a, monitors_raw);
    let output = output_opts(&mut a);
    a.conflicts(&[
        &["--all", "--focused", "--monitor"],
        &["--count", "--format"],
        &["--count", "--json"],
    ]);
    a.finish()?;
    let all = a.b("--all");
    let focused = a.b("--focused");
    let visible = a.n("--visible");
    let empty = a.n("--empty");
    let has_filters = !monitors.is_empty() || visible.is_some() || empty.is_some();
    ensure(
        all || focused || !monitors.is_empty(),
        "Mandatory option is not specified (--all|--focused|--monitor)",
    )?;
    ensure(
        !all || !has_filters,
        "--all conflicts with any other \"filtering\" options",
    )?;
    ensure(
        !focused || !has_filters,
        "--focused conflicts with all other \"filtering\" options",
    )?;
    check_json_format(&output)?;
    let (monitors, visible) = if all {
        (vec![MonitorFilter::All], visible)
    } else if focused {
        (vec![MonitorFilter::Focused], Some(true))
    } else {
        (monitors, visible)
    };
    Ok(Command::ListWorkspaces {
        monitors,
        visible,
        empty,
        focused,
        output,
    })
}

fn parse_test(mut a: A, negate: bool) -> Result<Command, String> {
    let lhs = a.mandatory("<lhs>");
    let op = a.mandatory("<operator>");
    let rhs = a.mandatory("<rhs>");
    if let Some(lhs) = &lhs {
        match raw_tokens(&lhs.v) {
            Ok(tokens) => match tokens.as_slice() {
                [RawToken::Var(name)] => match Var::from_name(name) {
                    Some(v) if !v.is_plain() => {}
                    _ => a.errors.push(format!(
                        "Can't parse '{name}'.\nPossible values: {}",
                        Var::possible_values(false)
                    )),
                },
                _ => a
                    .errors
                    .push("Left hand side must be a single interpolation variable".into()),
            },
            Err(e) => a.errors.push(e),
        }
    }
    let regex = match op.as_ref().map(|p| p.v.as_str()) {
        Some("=") => false,
        Some("~=") => true,
        Some(other) => {
            a.errors
                .push(format!("Can't parse '{other}'.\nPossible values: (=|~=)"));
            false
        }
        None => false,
    };
    if let Some(rhs) = &rhs {
        match raw_tokens(&rhs.v) {
            Ok(tokens) if tokens.iter().any(|t| matches!(t, RawToken::Var(_))) => a
                .errors
                .push("Right hand side doesn't allow interpolation variables".into()),
            Ok(_) => {
                if regex {
                    if let Err(e) = regex::RegexBuilder::new(&rhs.v)
                        .case_insensitive(true)
                        .build()
                    {
                        a.errors.push(format!("Can't parse '{}' regex: {e}", rhs.v));
                    }
                }
            }
            Err(e) => a.errors.push(e),
        }
    }
    a.finish()?;
    Ok(Command::Test {
        negate,
        lhs: lhs.map(|p| p.v).unwrap_or_default(),
        regex,
        rhs: rhs.map(|p| p.v).unwrap_or_default(),
    })
}

// ---------------------------------------------------------------------------------------------
// USAGE texts. Generated from AeroSpace (MIT) docs (`Sources/Common/cmdHelpGenerated.swift`).

const USAGES: &[(&str, &str)] = &[
    ("balance-sizes", "USAGE: balance-sizes [-h|--help] [--workspace <workspace>]"),
    ("close", "USAGE: close [-h|--help] [--quit-if-last-window] [--window-id <window-id>]"),
    ("close-all-windows-but-current", "USAGE: close-all-windows-but-current [-h|--help] [--quit-if-last-window]"),
    (
        "config",
        "USAGE: config [-h|--help] --get <name> [--json] [--keys]
   OR: config [-h|--help] --major-keys
   OR: config [-h|--help] --all-keys
   OR: config [-h|--help] --config-path",
    ),
    ("debug-windows", "USAGE: debug-windows [-h|--help] [--window-id <window-id>]"),
    ("echo", "USAGE: echo [-h|--help] [--stderr] [--window-id <window-id>] -- <string>..."),
    (
        "enable",
        "USAGE: enable [-h|--help] toggle
   OR: enable [-h|--help] on [--fail-if-noop]
   OR: enable [-h|--help] off [--fail-if-noop]",
    ),
    ("eval", "USAGE: eval [-h|--help] [--stdin] [--] <aerospace-shell-expr>"),
    ("exec-and-forget", "USAGE: exec-and-forget <bash-script>"),
    ("false", "USAGE: false [-h|--help]"),
    ("flatten-workspace-tree", "USAGE: flatten-workspace-tree [-h|--help] [--workspace <workspace>]"),
    ("focus-back-and-forth", "USAGE: focus-back-and-forth [-h|--help]"),
    (
        "focus-monitor",
        "USAGE: focus-monitor [-h|--help] [--wrap-around] (left|down|up|right)
   OR: focus-monitor [-h|--help] [--wrap-around] (next|prev)
   OR: focus-monitor [-h|--help] [--] <monitor-pattern>...",
    ),
    (
        "focus",
        "USAGE: focus [-h|--help] [--ignore-floating] [--wrap-around]
             [--boundaries <boundary>] [--boundaries-action <action>]
             [--fail-if-fullscreen] [--fail-if-macos-native-fullscreen]
             (left|down|up|right)
   OR: focus [-h|--help] [--ignore-floating] [--wrap-around]
             [--boundaries <boundary>] [--boundaries-action <action>]
             (dfs-next|dfs-prev)
   OR: focus [-h|--help] --window-id <window-id>
   OR: focus [-h|--help] --dfs-index <dfs-index>",
    ),
    (
        "fullscreen",
        "USAGE: fullscreen [-h|--help]     [--window-id <window-id>] [--no-outer-gaps]
   OR: fullscreen [-h|--help] on  [--window-id <window-id>] [--no-outer-gaps] [--fail-if-noop]
   OR: fullscreen [-h|--help] off [--window-id <window-id>] [--fail-if-noop]",
    ),
    ("join-with", "USAGE: join-with [-h|--help] [--window-id <window-id>] (left|down|up|right)"),
    (
        "layout",
        "USAGE: layout [-h|--help] [--window-id <window-id>|--workspace <workspace>]
              [--root] [--fail-if-noop]
              (<target-layout>)...",
    ),
    (
        "layout-preset",
        "USAGE: layout-preset [-h|--help] [--workspace <workspace>] <preset-name>
   OR: layout-preset [-h|--help] [--workspace <workspace>] --cycle
   OR: layout-preset [-h|--help] [--workspace <workspace>] --forget",
    ),
    (
        "list-apps",
        "USAGE: list-apps [-h|--help] [--macos-native-hidden [no]] [--format <output-format>] [--count] [--json]",
    ),
    ("list-exec-env-vars", "USAGE: list-exec-env-vars [-h|--help]"),
    ("list-modes", "USAGE: list-modes [-h|--help] [--current] [--count] [--json]"),
    (
        "list-monitors",
        "USAGE: list-monitors [-h|--help] [--focused [no]] [--mouse [no]] [--format <output-format>] [--count] [--json]",
    ),
    (
        "list-windows",
        "USAGE: list-windows [-h|--help] (--workspace <workspace>...|--monitor <monitor>...)
                    [--monitor <monitor>...] [--workspace <workspace>...]
                    [--pid <pid>] [--app-bundle-id <app-bundle-id>] [--format <output-format>]
                    [--count] [--json]
   OR: list-windows [-h|--help] --all [--format <output-format>] [--count] [--json]
   OR: list-windows [-h|--help] --focused [--format <output-format>] [--count] [--json]",
    ),
    (
        "list-workspaces",
        "USAGE: list-workspaces [-h|--help] --monitor <monitor>... [--visible [no]] [--empty [no]] [--format <output-format>] [--count] [--json]
   OR: list-workspaces [-h|--help] --all [--format <output-format>] [--count] [--json]
   OR: list-workspaces [-h|--help] --focused [--format <output-format>] [--count] [--json]",
    ),
    (
        "macos-native-fullscreen",
        "USAGE: macos-native-fullscreen [-h|--help] [--window-id <window-id>]
   OR: macos-native-fullscreen [-h|--help] [--window-id <window-id>] [--fail-if-noop] on
   OR: macos-native-fullscreen [-h|--help] [--window-id <window-id>] [--fail-if-noop] off",
    ),
    ("macos-native-minimize", "USAGE: macos-native-minimize [-h|--help] [--window-id <window-id>]"),
    ("mode", "USAGE: mode [-h|--help] [--] <binding-mode>"),
    ("move-mouse", "USAGE: move-mouse [-h|--help] [--fail-if-noop] <mouse-position>"),
    (
        "move-node-to-monitor",
        "USAGE: move-node-to-monitor [-h|--help] [--window-id <window-id>] [--focus-follows-window]
                            [--wrap-around] (left|down|up|right|next|prev)
   OR: move-node-to-monitor [-h|--help] [--window-id <window-id>] [--focus-follows-window]
                            [--fail-if-noop] [--] <monitor-pattern>...",
    ),
    (
        "move-node-to-workspace",
        "USAGE: move-node-to-workspace [-h|--help] [--focus-follows-window] [--wrap-around]
                              [--stdin|--no-stdin]
                              (next|prev)
   OR: move-node-to-workspace [-h|--help] [--focus-follows-window] [--fail-if-noop]
                              [--window-id <window-id>] [--] <workspace-name>",
    ),
    (
        "move-workspace-to-monitor",
        "USAGE: move-workspace-to-monitor [-h|--help] [--workspace <workspace>] [--wrap-around] (left|down|up|right)
   OR: move-workspace-to-monitor [-h|--help] [--workspace <workspace>] [--wrap-around] (next|prev)
   OR: move-workspace-to-monitor [-h|--help] [--workspace <workspace>] [--] <monitor-pattern>...",
    ),
    (
        "move",
        "USAGE: move [-h|--help] [--window-id <window-id>] [--boundaries <boundary>]
            [--boundaries-action <boundary-action>] [--fail-if-fullscreen]
            [--fail-if-macos-native-fullscreen] (left|down|up|right)",
    ),
    ("reload-config", "USAGE: reload-config [-h|--help] [--no-gui] [--dry-run] [--warnings-as-errors]"),
    (
        "resize",
        "USAGE: resize [-h|--help] [--window-id <window-id>] (smart|smart-opposite|width|height) [+|-]<number>",
    ),
    (
        "run-callback",
        "USAGE: run-callback [-h|--help] [--for-every-window|--window-id <window-id>] on-window-detected
   OR: run-callback [-h|--help] (on-focus-changed|on-focused-monitor-changed)",
    ),
    ("split", "USAGE: split [-h|--help] [--window-id <window-id>] (horizontal|vertical|opposite)"),
    ("subscribe", "USAGE: subscribe [-h|--help] [--all] [--no-send-initial] [<event>...]"),
    ("summon-workspace", "USAGE: summon-workspace [-h|--help] [--fail-if-noop] [--] <workspace>"),
    (
        "swap",
        "USAGE: swap [-h|--help] [--window-id <window-id>] [--swap-focus]
            [--wrap-around] (left|down|up|right|dfs-next|dfs-prev)",
    ),
    (
        "test-not",
        "USAGE: test-not [-h|--help] <lhs> = <rhs>
   OR: test-not [-h|--help] <lhs> ~= <rhs>",
    ),
    (
        "test",
        "USAGE: test [-h|--help] <lhs> = <rhs>
   OR: test [-h|--help] <lhs> ~= <rhs>",
    ),
    ("trigger-binding", "USAGE: trigger-binding [-h|--help] --mode <mode-id> [--] <binding>"),
    ("true", "USAGE: true [-h|--help]"),
    (
        "volume",
        "USAGE: volume [-h|--help] (up|down) [--no-gui]
   OR: volume [-h|--help] (mute-toggle|mute-off|mute-on) [--no-gui]
   OR: volume [-h|--help] set <number> [--no-gui]",
    ),
    ("workspace-back-and-forth", "USAGE: workspace-back-and-forth [-h|--help]"),
    (
        "workspace",
        "USAGE: workspace [-h|--help] [--auto-back-and-forth] [--fail-if-noop] [--] <workspace-name>
   OR: workspace [-h|--help] [--wrap-around] [--stdin|--no-stdin] (next|prev)",
    ),
];

const AEROSPACE_HELP: &str = include_str!("../../../docs/reference/aerospace-0.21.3/help.txt");

fn top_level_help() -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in AEROSPACE_HELP.trim_end().lines() {
        let line = line
            .replace("aerospace", "windoz")
            .replace("AeroSpace", "windoz");
        let is_layout = line.trim_start().starts_with("layout ");
        lines.push(line);
        if is_layout {
            lines.push(format!(
                "  {:<32}{}",
                "layout-preset",
                "Apply, cycle through or forget a layout preset of the workspace (windoz-only)"
            ));
        }
    }
    lines.join("\n")
}
