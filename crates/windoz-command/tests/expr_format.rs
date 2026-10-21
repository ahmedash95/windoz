use windoz_command::expr::{self, Expr};
use windoz_command::format::{Row, Segment, Template, Value, Var};
use windoz_command::*;

fn cmd(s: &str) -> Expr {
    Expr::Command(parse_args(&split_words(s).unwrap()).unwrap())
}

#[test]
fn expr_precedence_follows_aerospace() {
    // `&&` binds tighter than `||` (AeroSpace diverges from POSIX here), `;` loosest.
    assert_eq!(
        expr::parse("true || false && true").unwrap(),
        Expr::Or(
            Box::new(cmd("true")),
            Box::new(Expr::And(Box::new(cmd("false")), Box::new(cmd("true"))))
        )
    );
    assert_eq!(
        expr::parse("true && false || true").unwrap(),
        Expr::Or(
            Box::new(Expr::And(Box::new(cmd("true")), Box::new(cmd("false")))),
            Box::new(cmd("true"))
        )
    );
    // left-associative chains
    assert_eq!(
        expr::parse("true && false && true").unwrap(),
        Expr::And(
            Box::new(Expr::And(Box::new(cmd("true")), Box::new(cmd("false")))),
            Box::new(cmd("true"))
        )
    );
    assert_eq!(
        expr::parse("workspace 1; workspace 2 && workspace 3").unwrap(),
        Expr::Seq(vec![
            cmd("workspace 1"),
            Expr::And(Box::new(cmd("workspace 2")), Box::new(cmd("workspace 3")))
        ])
    );
    // parens override
    assert_eq!(
        expr::parse("(true || false) && true").unwrap(),
        Expr::And(
            Box::new(Expr::Or(Box::new(cmd("true")), Box::new(cmd("false")))),
            Box::new(cmd("true"))
        )
    );
    // pipes bind tightest
    assert_eq!(
        expr::parse("echo -- a b | workspace --stdin next || true").unwrap(),
        Expr::Or(
            Box::new(Expr::Pipe(vec![
                cmd("echo -- a b"),
                cmd("workspace --stdin next")
            ])),
            Box::new(cmd("true"))
        )
    );
}

#[test]
fn expr_quoting_newlines_comments() {
    assert_eq!(
        expr::parse("echo -- 'a; b' \"c && d\"").unwrap(),
        Expr::Command(Command::Echo {
            stderr: false,
            window_id: None,
            strings: vec!["a; b".into(), "c && d".into()]
        })
    );
    assert_eq!(
        expr::parse("workspace 1 # go home\nworkspace 2;;\n").unwrap(),
        Expr::Seq(vec![cmd("workspace 1"), cmd("workspace 2")])
    );
    assert_eq!(
        expr::parse("workspace 1 &&\n  workspace 2").unwrap(),
        Expr::And(Box::new(cmd("workspace 1")), Box::new(cmd("workspace 2")))
    );
    assert!(expr::parse("").unwrap().is_empty());
    assert!(expr::parse("  # only a comment").unwrap().is_empty());
    assert_eq!(expr::parse("workspace 1").unwrap(), cmd("workspace 1"));
    assert_eq!(expr::parse("workspace 1;").unwrap(), cmd("workspace 1"));
}

#[test]
fn expr_errors() {
    for (src, msg) in [
        ("true &&", "Expected at least one word. Got: 'End of input'"),
        ("|| true", "Expected at least one word. Got: '||'"),
        ("(true", "Expected ')'. Got: 'End of input'"),
        ("true)", "Unexpected token ')'"),
        ("()", "Empty parentheses"),
        (
            "eval true",
            "Illegal eval (Tip: nested evals are forbidden)",
        ),
        (
            "true; eval true",
            "Illegal eval (Tip: nested evals are forbidden)",
        ),
        ("echo -- 'x", "Unclosed single quote"),
    ] {
        assert_eq!(expr::parse(src).unwrap_err().message, msg, "{src}");
    }
    // command errors bubble up with usage
    let e = expr::parse("workspace 1 && focus nowhere").unwrap_err();
    assert!(e.message.contains("Can't parse 'nowhere'"));
    assert!(e.usage.unwrap().starts_with("USAGE: focus"));
}

#[test]
fn expr_commands_and_describe() {
    let e = expr::parse("a-b-c-not-a-command").unwrap_err();
    assert_eq!(e.message, "Unrecognized subcommand 'a-b-c-not-a-command'");
    let e = expr::parse("workspace 1; move-node-to-workspace 2 | true").unwrap();
    assert_eq!(e.commands().len(), 3);

    assert_eq!(expr::describe("workspace   1").unwrap(), "workspace 1");
    assert_eq!(
        expr::describe("echo -- 'a b' \"it's\"").unwrap(),
        "echo -- 'a b' \"it's\""
    );
    assert_eq!(
        expr::describe("a1 ;b1&&c1||d1|e1").unwrap(),
        "a1; b1 && c1 || d1 | e1"
    );
    assert_eq!(expr::describe("(a || b) && c").unwrap(), "(a || b) && c");
    assert_eq!(
        expr::describe("exec-and-forget  open -a 'X Y'").unwrap(),
        "exec-and-forget  open -a 'X Y'"
    );
    assert_eq!(
        expr::join_args(&["a", "b c", "it's", "say \"x\"", ""]),
        "a 'b c' \"it's\" 'say \"x\"' ''"
    );
}

struct W {
    id: i64,
    app: &'static str,
    title: &'static str,
    fs: bool,
}

impl Row for W {
    fn get(&self, var: Var) -> Option<Value> {
        match var {
            Var::WindowId => Some(Value::Int(self.id)),
            Var::AppName => Some(Value::Str(self.app.into())),
            Var::WindowTitle => Some(Value::Str(self.title.into())),
            Var::WindowIsFullscreen => Some(Value::Bool(self.fs)),
            _ => None,
        }
    }
}

#[test]
fn template_parse() {
    assert_eq!(
        Template::parse("%{window-id}%{right-padding} | %{app-name}").unwrap(),
        Template(vec![
            Segment::Var(Var::WindowId),
            Segment::Var(Var::RightPadding),
            Segment::Literal(" | ".into()),
            Segment::Var(Var::AppName),
        ])
    );
    assert_eq!(
        Template::parse("100%").unwrap(),
        Template(vec![Segment::Literal("100%".into())])
    );
    assert_eq!(
        Template::parse("50%x").unwrap(),
        Template(vec![Segment::Literal("50%x".into())])
    );
    assert_eq!(
        Template::parse("%%{workspace}").unwrap(),
        Template(vec![
            Segment::Literal("%".into()),
            Segment::Var(Var::Workspace)
        ])
    );
    assert_eq!(
        Template::parse("%{window-layout}").unwrap(),
        Template(vec![Segment::Var(Var::WindowParentContainerLayout)])
    );
    assert_eq!(Template::parse("").unwrap(), Template(vec![]));
    assert!(Template::parse("%{nope}")
        .unwrap_err()
        .starts_with("Can't parse 'nope'.\nPossible values: (window-id|"));
    assert_eq!(
        Template::parse("%{abc").unwrap_err(),
        "Unbalanced curly braces"
    );
    assert_eq!(
        Template::parse("%{a{b}").unwrap_err(),
        "Can't parse 'a{' inside interpolation (Open curly brace is invalid character)"
    );
    assert_eq!(
        Template::parse("%{a%}").unwrap_err(),
        "Can't parse 'a%' inside interpolation ('%' is disallowed character)"
    );
    let t = Template::parse("%{app-name} %{window-id} %{app-name}%{tab}").unwrap();
    assert_eq!(t.vars(), vec![Var::AppName, Var::WindowId, Var::Tab]);
    for v in Var::ALL {
        assert_eq!(Var::from_name(v.name()), Some(v));
    }
}

#[test]
fn render_lines_aligns_right_padding_columns() {
    let rows = [
        W {
            id: 2,
            app: "a",
            title: "x",
            fs: false,
        },
        W {
            id: 100,
            app: "bb",
            title: "y",
            fs: true,
        },
    ];
    let refs: Vec<&dyn Row> = rows.iter().map(|r| r as &dyn Row).collect();
    let t =
        Template::parse("%{window-id}%{right-padding} | %{app-name}%{right-padding} END").unwrap();
    assert_eq!(
        t.render_lines(&refs).unwrap(),
        vec!["2   | a  END", "100 | bb END"]
    );
    // default list-windows format: last column is not padded
    let t = Template::default_list_windows();
    assert_eq!(
        t.render_lines(&refs).unwrap(),
        vec!["2   | a  | x", "100 | bb | y"]
    );
    // multi-byte characters count as one column
    let rows = [
        W {
            id: 1,
            app: "Zoë",
            title: "",
            fs: false,
        },
        W {
            id: 2,
            app: "Mail",
            title: "",
            fs: false,
        },
    ];
    let refs: Vec<&dyn Row> = rows.iter().map(|r| r as &dyn Row).collect();
    let t = Template::parse("%{app-name}%{right-padding}|").unwrap();
    assert_eq!(t.render_lines(&refs).unwrap(), vec!["Zoë |", "Mail|"]);
    // newline / tab / bools
    let t = Template::parse("%{window-id}%{tab}X%{newline}%{window-is-fullscreen}").unwrap();
    assert_eq!(t.render_lines(&refs[..1]).unwrap(), vec!["1\tX\nfalse"]);
    // var that doesn't apply to the row kind
    let t = Template::parse("%{workspace}").unwrap();
    assert_eq!(
        t.render_lines(&refs).unwrap_err(),
        "Unknown interpolation variable 'workspace' for this command"
    );
    assert_eq!(t.render_lines(&[]).unwrap(), Vec::<String>::new());
}

#[test]
fn render_json_matches_aerospace_pretty_printing() {
    let rows = [
        W {
            id: 42,
            app: "Finder",
            title: "a/b \"q\"",
            fs: true,
        },
        W {
            id: 7,
            app: "Zoë",
            title: "",
            fs: false,
        },
    ];
    let refs: Vec<&dyn Row> = rows.iter().map(|r| r as &dyn Row).collect();
    let t = Template::parse("%{window-id} %{window-title} %{window-is-fullscreen}").unwrap();
    assert_eq!(
        t.render_json(&refs).unwrap(),
        "[\n  {\n    \"window-id\" : 42,\n    \"window-is-fullscreen\" : true,\n    \"window-title\" : \"a/b \\\"q\\\"\"\n  },\n  {\n    \"window-id\" : 7,\n    \"window-is-fullscreen\" : false,\n    \"window-title\" : \"\"\n  }\n]"
    );
    // default format with padding and literals: those are ignored
    let t = Template::default_list_windows();
    assert_eq!(
        t.render_json(&refs[1..]).unwrap(),
        "[\n  {\n    \"app-name\" : \"Zoë\",\n    \"window-id\" : 7,\n    \"window-title\" : \"\"\n  }\n]"
    );
    // empty array and newline/tab keys, like Swift's JSONEncoder
    assert_eq!(t.render_json(&[]).unwrap(), "[\n\n]");
    let t = Template::parse("%{window-id}%{newline}%{tab}").unwrap();
    assert_eq!(
        t.render_json(&refs[1..]).unwrap(),
        "[\n  {\n    \"newline\" : \"\\n\",\n    \"tab\" : \"\\t\",\n    \"window-id\" : 7\n  }\n]"
    );
    assert!(Template::parse("%{monitor-name}")
        .unwrap()
        .render_json(&refs)
        .is_err());
}

#[test]
fn json_format_compatibility() {
    assert!(Template::parse("%{window-id} %{app-name}")
        .unwrap()
        .json_compatibility_error()
        .is_none());
    assert!(Template::parse("%{window-id}%{right-padding}")
        .unwrap()
        .json_compatibility_error()
        .is_some());
    assert!(Template::parse("%{window-id} |")
        .unwrap()
        .json_compatibility_error()
        .is_some());
}

/// Every command string in the user's config and the upstream default config parses.
#[test]
fn every_command_string_in_fixture_configs_parses() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let mut total = 0;
    for path in [
        "fixtures/user-config/aerospace.toml",
        "docs/reference/aerospace-0.21.3/default-config.toml",
    ] {
        let src = std::fs::read_to_string(format!("{root}/{path}")).unwrap();
        let table: toml::Table = src.parse().unwrap();
        let mut strings: Vec<String> = Vec::new();
        let mut push = |v: &toml::Value| match v {
            toml::Value::String(s) => strings.push(s.clone()),
            toml::Value::Array(a) => a
                .iter()
                .filter_map(|x| x.as_str())
                .for_each(|s| strings.push(s.to_string())),
            _ => {}
        };
        for key in [
            "after-startup-command",
            "on-focus-changed",
            "on-focused-monitor-changed",
            "on-mode-changed",
        ] {
            if let Some(v) = table.get(key) {
                push(v);
            }
        }
        for (_, mode) in table["mode"].as_table().unwrap() {
            for (_, v) in mode["binding"].as_table().unwrap() {
                push(v);
            }
        }
        if let Some(cbs) = table.get("on-window-detected").and_then(|v| v.as_array()) {
            for cb in cbs {
                push(&cb["run"]);
            }
        }
        for s in &strings {
            let c = parse_command_string(s).unwrap_or_else(|e| panic!("{path}: '{s}': {e}"));
            assert!(
                !matches!(c, Command::Eval { .. }),
                "{s} should be a single command"
            );
            total += 1;
        }
    }
    assert!(total > 200, "parsed {total} command strings");
    // spot checks
    assert_eq!(
        parse_command_string("exec-and-forget ~/.config/aerospace/scripts/cycle-layout.sh forget")
            .unwrap(),
        Command::ExecAndForget {
            script: "~/.config/aerospace/scripts/cycle-layout.sh forget".into()
        }
    );
    assert_eq!(
        parse_command_string("layout tiles horizontal vertical").unwrap(),
        Command::Layout {
            targets: vec![LayoutArg::Tiles, LayoutArg::Horizontal, LayoutArg::Vertical],
            window_id: None,
            workspace: None,
            root: false,
            fail_if_noop: false
        }
    );
}
