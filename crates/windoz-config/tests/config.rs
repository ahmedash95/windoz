use std::collections::BTreeMap;

use windoz_command::*;
use windoz_config::keys::{self, kvk, parse_hotkey, KeyMappingPreset};
use windoz_config::*;
use windoz_types::{ContainerLayout, Hotkey, Modifiers};

const USER_AEROSPACE: &str = include_str!("../../../fixtures/user-config/aerospace.toml");
const USER_WINDOZ: &str = include_str!("../../../fixtures/user-config/windoz.toml");

fn parse_ok(src: &str) -> Config {
    let p = parse_config(src);
    assert_eq!(p.errors, vec![], "errors");
    assert_eq!(p.warnings, vec![], "warnings");
    p.config
}

fn errors(src: &str) -> Vec<String> {
    parse_config(src)
        .errors
        .iter()
        .map(|e| e.to_string())
        .collect()
}

fn binding<'a>(c: &'a Config, mode: &str, notation: &str) -> &'a Binding {
    c.modes[mode]
        .bindings
        .iter()
        .find(|b| b.notation == notation)
        .unwrap_or_else(|| panic!("{mode}.{notation}"))
}

fn hk(mods: Modifiers, key_code: u16) -> Hotkey {
    Hotkey {
        key_code,
        modifiers: mods,
    }
}

fn all_commands(c: &Config) -> Vec<&Command> {
    let mut out: Vec<&Command> = Vec::new();
    out.extend(&c.after_startup_command);
    out.extend(&c.on_focus_changed);
    out.extend(&c.on_focused_monitor_changed);
    out.extend(&c.on_mode_changed);
    for m in c.modes.values() {
        for b in &m.bindings {
            out.extend(&b.commands);
        }
    }
    for cb in &c.on_window_detected {
        out.extend(&cb.run);
    }
    out
}

const LETTERS: &str = "abcdefgimnopqrstuvwxyz";

#[test]
fn user_aerospace_config_parses_with_zero_errors_and_warnings() {
    let c = parse_ok(USER_AEROSPACE);
    assert_eq!(c.config_version, 2);
    assert!(!c.start_at_login);
    assert!(!c.auto_reload_config);
    assert!(c.enable_normalization_flatten_containers);
    assert!(c.enable_normalization_opposite_orientation_for_nested_containers);
    assert_eq!(c.accordion_padding, 0);
    assert_eq!(c.default_root_container_layout, ContainerLayout::Tiles);
    assert_eq!(
        c.default_root_container_orientation,
        DefaultOrientation::Auto
    );
    assert_eq!(
        c.on_focused_monitor_changed,
        vec![Command::MoveMouse {
            position: MousePosition::MonitorLazyCenter,
            fail_if_noop: false
        }]
    );
    assert!(!c.automatically_unhide_macos_hidden_apps);
    assert!(!c.focus_follows_mouse);
    assert_eq!(c.key_mapping_preset, KeyMappingPreset::Qwerty);
    assert_eq!(c.on_mode_changed, vec![]);

    // gaps: 10 everywhere
    let ten = GapValue::Constant(10);
    assert_eq!(
        c.gaps,
        Gaps {
            inner_horizontal: ten.clone(),
            inner_vertical: ten.clone(),
            outer_left: ten.clone(),
            outer_bottom: ten.clone(),
            outer_top: ten.clone(),
            outer_right: ten
        }
    );

    // 31 persistent workspaces: 1-9 and 22 letters
    assert_eq!(c.persistent_workspaces.len(), 31);
    let expected: Vec<String> = (1..=9)
        .map(|i| i.to_string())
        .chain(LETTERS.chars().map(|l| l.to_ascii_uppercase().to_string()))
        .collect();
    assert_eq!(c.persistent_workspaces, expected);

    // force assignment: 1-10 → main, letters → [secondary, main]
    assert_eq!(c.workspace_to_monitor_force_assignment.len(), 32);
    assert_eq!(
        c.workspace_to_monitor_force_assignment["1"],
        vec![MonitorPattern::Main]
    );
    assert_eq!(
        c.workspace_to_monitor_force_assignment["10"],
        vec![MonitorPattern::Main]
    );
    assert_eq!(
        c.workspace_to_monitor_force_assignment["A"],
        vec![MonitorPattern::Secondary, MonitorPattern::Main]
    );
    assert_eq!(
        c.workspace_to_monitor_force_assignment["Z"],
        vec![MonitorPattern::Secondary, MonitorPattern::Main]
    );

    // modes and binding counts
    assert_eq!(c.modes.keys().collect::<Vec<_>>(), vec!["main", "service"]);
    assert_eq!(c.modes["main"].bindings.len(), 81);
    assert_eq!(c.modes["service"].bindings.len(), 8);

    // hooks: scripts via exec-and-forget
    assert_eq!(
        c.after_startup_command,
        vec![
            Command::ExecAndForget {
                script: "~/.config/aerospace/scripts/workspace-memory.sh restore".into()
            },
            Command::ExecAndForget {
                script: "~/.config/aerospace/scripts/workspace-memory.sh watch".into()
            },
        ]
    );
    assert_eq!(c.on_focus_changed.len(), 2);
    assert_eq!(
        c.exec_on_workspace_change,
        vec![
            "/bin/bash".to_string(),
            "-c".into(),
            "~/.config/aerospace/scripts/hide-ghost-windows.sh; ~/.config/aerospace/scripts/workspace-memory.sh save".into()
        ]
    );

    // on-window-detected
    assert_eq!(
        c.on_window_detected,
        vec![WindowDetectedCallback {
            app_id: None,
            app_name_regex_substring: None,
            window_title_regex_substring: None,
            workspace: None,
            during_startup: Some(false),
            check_further_callbacks: true,
            run: vec![Command::ExecAndForget {
                script: "~/.config/aerospace/scripts/workspace-memory.sh place".into()
            }],
            if_command: None,
        }]
    );

    // spot-check bindings
    let b = binding(&c, "main", "alt-slash");
    assert_eq!(b.hotkey, hk(Modifiers::ALT, kvk::SLASH));
    assert_eq!(b.commands.len(), 2);
    assert_eq!(
        b.commands[0],
        Command::Layout {
            targets: vec![LayoutArg::Tiles, LayoutArg::Horizontal, LayoutArg::Vertical],
            window_id: None,
            workspace: None,
            root: false,
            fail_if_noop: false
        }
    );
    let b = binding(&c, "main", "cmd-alt-ctrl-left");
    assert_eq!(
        b.hotkey,
        hk(
            Modifiers::CMD | Modifiers::ALT | Modifiers::CTRL,
            kvk::LEFT_ARROW
        )
    );
    assert_eq!(
        b.commands,
        vec![Command::Swap {
            target: SwapTarget::Dfs(DfsDirection::DfsNext),
            window_id: None,
            swap_focus: false,
            wrap_around: true
        }]
    );
    assert_eq!(
        binding(&c, "main", "alt-ctrl-h").commands,
        vec![Command::Workspace {
            target: WorkspaceTarget::NextPrev(NextPrev::Prev),
            auto_back_and_forth: false,
            fail_if_noop: false,
            wrap_around: true,
            stdin: false
        }]
    );
    assert_eq!(
        binding(&c, "main", "alt-minus").commands,
        vec![Command::Resize {
            dimension: ResizeDimension::Smart,
            amount: ResizeAmount::Subtract(50.0),
            window_id: None
        }]
    );
    assert_eq!(
        binding(&c, "main", "alt-shift-semicolon").hotkey,
        hk(Modifiers::ALT | Modifiers::SHIFT, kvk::SEMICOLON)
    );
    assert_eq!(
        binding(&c, "main", "alt-shift-semicolon").commands,
        vec![Command::Mode {
            name: "service".into()
        }]
    );
    assert_eq!(
        binding(&c, "main", "alt-shift-tab").commands,
        vec![Command::MoveWorkspaceToMonitor {
            workspace: None,
            target: MonitorTarget::NextPrev(NextPrev::Next),
            wrap_around: true
        }]
    );
    assert_eq!(
        binding(&c, "service", "esc").commands,
        vec![
            Command::ReloadConfig {
                no_gui: false,
                dry_run: false,
                warnings_as_errors: false
            },
            Command::Mode {
                name: "main".into()
            }
        ]
    );
    assert_eq!(
        binding(&c, "service", "backspace").hotkey,
        hk(Modifiers::empty(), kvk::DELETE)
    );
    assert_eq!(
        binding(&c, "service", "f").commands[0],
        Command::Layout {
            targets: vec![LayoutArg::Floating, LayoutArg::Tiling],
            window_id: None,
            workspace: None,
            root: false,
            fail_if_noop: false
        }
    );
    // windoz-only features on (default) in an AeroSpace config
    assert!(
        c.remember_layout_presets && c.ignore_offscreen_windows && c.restore_workspaces_on_startup
    );
    assert!(c.remember_monitor_setups && c.app_workspace_memory.enabled && !c.show_mode_hud);
    assert_eq!(c.layout_presets, LayoutPreset::builtins());
}

#[test]
fn default_config_parses_and_is_config_default() {
    let c = parse_ok(DEFAULT_CONFIG_TOML);
    assert_eq!(c, Config::default());
    assert_eq!(c.config_version, 2);
    assert_eq!(c.accordion_padding, 30);
    assert_eq!(c.gaps, Gaps::zero());
    assert_eq!(c.persistent_workspaces.len(), 31);
    assert_eq!(
        c.modes["main"].bindings.len(),
        4 + 2 + 4 + 2 + 9 + 22 + 9 + 22 + 3
    );
    assert_eq!(c.modes["service"].bindings.len(), 8);
    assert_eq!(
        binding(&c, "main", "alt-shift-h").commands,
        vec![Command::Move {
            direction: windoz_types::Direction::Left,
            window_id: None,
            boundaries: Boundaries::Workspace,
            boundaries_action: MoveBoundariesAction::CreateImplicitContainer,
            fail_if_fullscreen: false,
            fail_if_macos_native_fullscreen: false,
        }]
    );
    assert_eq!(c.exec, ExecConfig::default());
    // windoz-only features on (default), built-in presets available
    assert!(
        c.remember_layout_presets && c.ignore_offscreen_windows && c.restore_workspaces_on_startup
    );
    assert!(c.remember_monitor_setups && c.app_workspace_memory.enabled && !c.show_mode_hud);
    assert_eq!(
        c.layout_presets
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        vec!["fullscreen", "column", "rows", "custom"]
    );
    assert_eq!(
        c.layout_preset("custom").unwrap().kind,
        PresetKind::MasterStack {
            main_ratio: 0.6,
            keep_main_size_when_alone: true
        }
    );
}

#[test]
fn user_windoz_config_parses_and_replaces_every_script() {
    let w = parse_ok(USER_WINDOZ);
    let a = parse_ok(USER_AEROSPACE);

    // no script calls anywhere
    for cmd in all_commands(&w) {
        assert!(
            !matches!(cmd, Command::ExecAndForget { .. } | Command::Eval { .. }),
            "{cmd:?}"
        );
    }
    assert!(w.after_startup_command.is_empty());
    assert!(w.on_focus_changed.is_empty());
    assert!(w.exec_on_workspace_change.is_empty());
    assert!(w.on_window_detected.is_empty());

    // windoz-only features on
    assert!(w.remember_layout_presets);
    assert!(w.ignore_offscreen_windows);
    assert!(w.restore_workspaces_on_startup);
    assert!(w.remember_monitor_setups);
    assert!(!w.show_mode_hud);
    assert_eq!(
        w.app_workspace_memory,
        AppWorkspaceMemory {
            enabled: true,
            roaming_apps: vec![]
        }
    );
    assert_eq!(w.layout_presets, LayoutPreset::builtins());

    // preset bindings
    let preset = |name: &str| Command::LayoutPreset {
        arg: LayoutPresetArg::Name(name.into()),
        workspace: None,
    };
    assert_eq!(
        binding(&w, "main", "alt-ctrl-left").commands,
        vec![Command::LayoutPreset {
            arg: LayoutPresetArg::Cycle,
            workspace: None
        }]
    );
    assert_eq!(
        binding(&w, "main", "alt-ctrl-f").commands,
        vec![preset("fullscreen")]
    );
    assert_eq!(
        binding(&w, "main", "alt-ctrl-c").commands,
        vec![preset("column")]
    );
    assert_eq!(
        binding(&w, "main", "alt-ctrl-r").commands,
        vec![preset("rows")]
    );
    assert_eq!(
        binding(&w, "main", "alt-ctrl-m").commands,
        vec![preset("custom")]
    );

    // manual layout bindings lose their `forget` script call, keep the rest
    let without_scripts = |cmds: &Vec<Command>| -> Vec<Command> {
        cmds.iter()
            .filter(|c| !matches!(c, Command::ExecAndForget { .. }))
            .cloned()
            .collect()
    };
    for (mode, key) in [
        ("main", "alt-slash"),
        ("main", "alt-comma"),
        ("service", "r"),
        ("service", "alt-shift-h"),
        ("service", "alt-shift-j"),
        ("service", "alt-shift-k"),
        ("service", "alt-shift-l"),
    ] {
        assert_eq!(
            binding(&w, mode, key).commands,
            without_scripts(&binding(&a, mode, key).commands),
            "{mode}.{key}"
        );
        assert_eq!(
            binding(&w, mode, key).commands.len() + 1,
            binding(&a, mode, key).commands.len()
        );
    }

    // every other binding and setting is identical
    let changed = [
        "alt-slash",
        "alt-comma",
        "alt-ctrl-left",
        "alt-ctrl-f",
        "alt-ctrl-c",
        "alt-ctrl-r",
        "alt-ctrl-m",
        "r",
        "alt-shift-h",
        "alt-shift-j",
        "alt-shift-k",
        "alt-shift-l",
    ];
    for mode in ["main", "service"] {
        assert_eq!(w.modes[mode].bindings.len(), a.modes[mode].bindings.len());
        for b in &a.modes[mode].bindings {
            let wb = binding(&w, mode, &b.notation);
            assert_eq!(wb.hotkey, b.hotkey);
            if !changed.contains(&b.notation.as_str()) {
                assert_eq!(wb, b, "{mode}.{}", b.notation);
            }
        }
    }
    let mut a_rest = a.clone();
    let mut w_rest = w.clone();
    for c in [&mut a_rest, &mut w_rest] {
        c.modes.clear();
        c.after_startup_command.clear();
        c.on_focus_changed.clear();
        c.exec_on_workspace_change.clear();
        c.on_window_detected.clear();
        c.remember_layout_presets = false;
        c.ignore_offscreen_windows = false;
        c.restore_workspaces_on_startup = false;
        c.remember_monitor_setups = false;
        c.app_workspace_memory.enabled = false;
    }
    assert_eq!(w_rest, a_rest);
}

#[test]
fn compound_command_strings() {
    let c = parse_ok(
        "config-version = 2\n[mode.main.binding]\nalt-1 = 'move-node-to-workspace 1; workspace 1'\nalt-2 = 'focus left || workspace 2'\nalt-3 = ''\n",
    );
    assert_eq!(
        binding(&c, "main", "alt-1").commands,
        vec![
            Command::MoveNodeToWorkspace {
                target: WorkspaceTarget::Name("1".into()),
                window_id: None,
                focus_follows_window: false,
                wrap_around: false,
                fail_if_noop: false,
                stdin: false
            },
            Command::Workspace {
                target: WorkspaceTarget::Name("1".into()),
                auto_back_and_forth: false,
                fail_if_noop: false,
                wrap_around: false,
                stdin: false
            },
        ]
    );
    assert_eq!(
        binding(&c, "main", "alt-2").commands,
        vec![Command::Eval {
            stdin: false,
            expr: Some("focus left || workspace 2".into())
        }]
    );
    assert_eq!(binding(&c, "main", "alt-3").commands, vec![]);
    assert_eq!(
        errors("[mode.main.binding]\nalt-1 = 'eval \"workspace 1\"'"),
        vec!["mode.main.binding.alt-1: Illegal eval (Tip: nested evals are forbidden)"]
    );
}

#[test]
fn on_window_detected_forms() {
    let p = parse_config(
        r#"
config-version = 2
on-window-detected = [
    { if = 'true', check-further-callbacks = true, run = ['layout floating', 'move-node-to-workspace W'] },
    { if.app-id = 'com.apple.systempreferences', run = [] },
    {},
    { if = 'test %{app-bundle-id} = org.alacritty', run = 'move-node-to-workspace T' },
    { if = '', run = '' },
    { check-further-callbacks = true, run = '' },
    { if.app-name-regex-substring = '^system settings$', if.window-title-regex-substring = 'x', if.workspace = 'A', if.during-aerospace-startup = true, run = 'exec-and-forget say hi' },
    { if.app-name-regex-substring = '(', run = [] },
    { if.bogus = 1, run = [] },
]
"#,
    );
    let msgs: Vec<String> = p.errors.iter().map(|e| e.to_string()).collect();
    assert_eq!(
        msgs,
        vec![
            "on-window-detected[2]: Omitting 'if' is error prone. You can use `if = 'true'` to preserve the previous behavior.\nBut heads up! You may have missed 'check-further-callbacks = true'".to_string(),
            "on-window-detected[2]: 'run' is mandatory key".into(),
            "on-window-detected[4]: Omitting 'if' is error prone. You can use `if = 'true'` to preserve the previous behavior.\nBut heads up! You may have missed 'check-further-callbacks = true'".into(),
            p.errors[3].to_string(),
            "on-window-detected[8].if.bogus: Unknown key".into(),
        ]
    );
    assert!(msgs[3]
        .starts_with("on-window-detected[7].if.app-name-regex-substring: Can't parse '(' regex"));
    let cbs = &p.config.on_window_detected;
    assert_eq!(cbs.len(), 5);
    assert_eq!(
        cbs[0].if_command,
        Some(windoz_command::expr::parse("true").unwrap())
    );
    assert!(cbs[0].check_further_callbacks);
    assert_eq!(cbs[0].run.len(), 2);
    assert_eq!(
        cbs[1].app_id.as_deref(),
        Some("com.apple.systempreferences")
    );
    assert_eq!(cbs[1].if_command, None);
    assert!(matches!(
        &cbs[2].if_command,
        Some(windoz_command::expr::Expr::Command(Command::Test { .. }))
    ));
    assert_eq!(cbs[3].if_command, None);
    assert!(cbs[3].check_further_callbacks);
    assert_eq!(
        cbs[4].app_name_regex_substring.as_deref(),
        Some("^system settings$")
    );
    assert_eq!(cbs[4].window_title_regex_substring.as_deref(), Some("x"));
    assert_eq!(cbs[4].workspace.as_deref(), Some("A"));
    assert_eq!(cbs[4].during_startup, Some(true));
    assert_eq!(
        cbs[4].run,
        vec![Command::ExecAndForget {
            script: "say hi".into()
        }]
    );
}

#[test]
fn gaps_constant_and_per_monitor() {
    let c = parse_ok(
        r#"
config-version = 2
[gaps]
    inner.horizontal = 10
    inner.vertical = [{ monitor."main" = 1 }, { monitor."secondary" = 2 }, 5]
    outer.left = 12
    outer.bottom = 13
    outer.top = [{ monitor."built-in" = 3 }, { monitor."secondary" = 4 }, 6]
    outer.right = [{ monitor.2 = 7 }, 8]
"#,
    );
    assert_eq!(c.gaps.inner_horizontal, GapValue::Constant(10));
    assert_eq!(
        c.gaps.inner_vertical,
        GapValue::PerMonitor {
            rules: vec![(MonitorPattern::Main, 1), (MonitorPattern::Secondary, 2)],
            default: 5
        }
    );
    assert_eq!(
        c.gaps.outer_top,
        GapValue::PerMonitor {
            rules: vec![
                (MonitorPattern::Regex("built-in".into()), 3),
                (MonitorPattern::Secondary, 4)
            ],
            default: 6
        }
    );
    assert_eq!(
        c.gaps.outer_right,
        GapValue::PerMonitor {
            rules: vec![(MonitorPattern::Number(2), 7)],
            default: 8
        }
    );
    assert_eq!(
        errors("[gaps]\ninner.horizontal = [true]\ninner.vertical = [{ foo.main = 1 }, { monitor = { foo = 2, bar = 3 } }, 1]\nouter.left = []\nouter.top = [5]\nouter.right = -1\nouter.bottom = 'x'"),
        vec![
            "gaps.inner.horizontal: The last item in the array must be of type Int",
            "gaps.inner.vertical[0]: The table is expected to have a single key 'monitor'",
            "gaps.inner.vertical[1].monitor: The table is expected to have a single key",
            "gaps.outer.bottom: Unsupported type: String, expected: Int or array",
            "gaps.outer.left: The array must not be empty",
            "gaps.outer.right: -1 must be a non-negative number",
            "gaps.outer.top: The array must contain at least one monitor pattern",
        ]
    );
}

#[test]
fn workspace_to_monitor_assignment() {
    let p = parse_config(
        r#"
config-version = 2
[workspace-to-monitor-force-assignment]
    workspace_name_1 = 1
    workspace_name_2 = 'main'
    workspace_name_3 = 'secondary'
    workspace_name_4 = 'built-in'
    workspace_name_6 = ['secondary', 1]
    7 = "foo"
    w7 = ['', 'main']
    w8 = 0
    w9 = true
"#,
    );
    let m = &p.config.workspace_to_monitor_force_assignment;
    assert_eq!(m["workspace_name_1"], vec![MonitorPattern::Number(1)]);
    assert_eq!(m["workspace_name_2"], vec![MonitorPattern::Main]);
    assert_eq!(m["workspace_name_3"], vec![MonitorPattern::Secondary]);
    assert_eq!(
        m["workspace_name_4"],
        vec![MonitorPattern::Regex("built-in".into())]
    );
    assert_eq!(
        m["workspace_name_6"],
        vec![MonitorPattern::Secondary, MonitorPattern::Number(1)]
    );
    assert_eq!(m["7"], vec![MonitorPattern::Regex("foo".into())]);
    assert_eq!(m["w7"], vec![MonitorPattern::Main]);
    assert_eq!(m["w8"], vec![]);
    let msgs: Vec<String> = p.errors.iter().map(|e| e.to_string()).collect();
    assert_eq!(
        msgs,
        vec![
            "workspace-to-monitor-force-assignment.w7[0]: Empty string is an illegal monitor description",
            "workspace-to-monitor-force-assignment.w8: Monitor sequence numbers uses 1-based indexing. Values less than 1 are illegal",
            "workspace-to-monitor-force-assignment.w9: Expected types are 'string' or 'int'. But actual type is 'bool'",
        ]
    );
}

#[test]
fn error_paths() {
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("config-version = 2\nunknownKey = true", vec!["unknownKey: Unknown top-level key"]),
        ("config-version = 2\n[gaps]\nunknownKey = true", vec!["gaps.unknownKey: Unknown key"]),
        ("config-version = 2\n[mode.main]\nbindings = {}", vec!["mode.main.bindings: Unknown key"]),
        (
            "config-version = 2\nenable-normalization-flatten-containers = 'true'",
            vec!["enable-normalization-flatten-containers: Expected type is 'Bool'. But actual type is 'String'"],
        ),
        ("config-version = 2\naccordion-padding = 'x'", vec!["accordion-padding: Expected type is 'Int'. But actual type is 'String'"]),
        ("config-version = 2\nexec-on-workspace-change = ['', 1]", vec!["exec-on-workspace-change[1]: Expected type is 'String'. But actual type is 'Int'"]),
        ("config-version = 2\npersistent-workspaces = ['a', 'a']", vec!["persistent-workspaces: Contains duplicated workspace names"]),
        ("config-version = 3", vec!["config-version: config-version must be in [1, 2] range"]),
        ("config-version = 2\n[mode.main.binding]\nalt-a = [1, 'focus right']", vec!["mode.main.binding.alt-a[0]: Expected type is 'String'. But actual type is 'Int'"]),
        (
            "config-version = 2\n[mode.main.binding]\nalt-hh = 'focus left'\naalt-j = 'focus down'\nalt-k = 'focus up'",
            vec!["mode.main.binding.aalt-j: Can't parse modifiers in 'aalt-j' binding", "mode.main.binding.alt-hh: Can't parse the key in 'alt-hh' binding"],
        ),
        (
            "config-version = 2\n[mode.main.binding]\nalt-a = 'focus nowhere'",
            vec!["mode.main.binding.alt-a: ERROR: Can't parse 'nowhere'.\n       Possible values: (left|down|up|right|dfs-next|dfs-prev)"],
        ),
        ("config-version = 2\n[mode.main.binding]\nalt-a = 'teleport'", vec!["mode.main.binding.alt-a: Unrecognized subcommand 'teleport'"]),
        (
            "config-version = 2\n[mode.main.binding]\nalt-shift-a = 'workspace 1'\nshift-alt-a = 'workspace 2'",
            vec!["mode.main.binding.shift-alt-a: 'alt-shift-a' Binding redeclaration"],
        ),
        ("config-version = 2\n[mode.foo.binding]\nalt-h = 'focus left'", vec!["mode: Please specify 'main' mode"]),
        ("config-version = 2\non-focus-changed = 1", vec!["on-focus-changed: Expected types are 'string' or 'array'. But actual type is 'int'"]),
        ("config-version = 2\ndefault-root-container-layout = 'bogus'", vec!["default-root-container-layout: Can't parse layout 'bogus'"]),
        (
            "config-version = 2\ndefault-root-container-orientation = 'diagonal'",
            vec!["default-root-container-orientation: Can't parse default container orientation 'diagonal'"],
        ),
        (
            "config-version = 2\nafter-login-command = ['exec-and-forget echo hi']",
            vec!["after-login-command: after-login-command is deprecated since AeroSpace 0.19.0. https://github.com/nikitabobko/AeroSpace/issues/1482"],
        ),
        ("config-version = 2\nafter-login-command = []", vec![]),
        (
            "config-version = 2\nindent-for-nested-containers-with-the-same-orientation = 30",
            vec!["indent-for-nested-containers-with-the-same-orientation: Deprecated. Please drop it from the config. See https://github.com/nikitabobko/AeroSpace/issues/96"],
        ),
        ("config-version = 2\nnon-empty-workspaces-root-containers-layout-on-startup = 'smart'", vec![]),
        (
            "config-version = 2\nnon-empty-workspaces-root-containers-layout-on-startup = 'tiles'",
            vec!["non-empty-workspaces-root-containers-layout-on-startup: 'non-empty-workspaces-root-containers-layout-on-startup' is deprecated. Please drop it from your config"],
        ),
        (
            "config-version = 2\nenable-normalization-flatten-containers = true\n[mode.main.binding]\n[mode.foo.binding]\nalt-s = 'split horizontal'",
            vec!["The config contains:\n1. usage of 'split' command\n2. enable-normalization-flatten-containers = true\nThese two settings don't play nicely together. 'split' command has no effect when enable-normalization-flatten-containers is disabled.\n\nMy recommendation: keep the normalizations enabled, and prefer 'join-with' over 'split'."],
        ),
        ("config-version = 2\nfocus-follows-mouse.enabled = 1", vec!["focus-follows-mouse.enabled: Expected type is 'Bool'. But actual type is 'Int'"]),
        ("config-version = 2\nfocus-follows-mouse.speed = 1", vec!["focus-follows-mouse.speed: Unknown key"]),
        ("config-version = 2\n[exec.env-vars]\nPWD = ''", vec!["exec.env-vars.PWD: Changing 'PWD' is not allowed"]),
        (
            "config-version = 2\n[exec.env-vars]\nFOO = '${BAR}'\nBAR = '${FOO}'",
            vec![
                "exec.env-vars.BAR: Env variable 'FOO' isn't presented in windoz env vars, or not available for interpolation (because it's mutated)",
                "exec.env-vars.FOO: Env variable 'BAR' isn't presented in windoz env vars, or not available for interpolation (because it's mutated)",
            ],
        ),
        ("config-version = 2\n[exec.env-vars]\nFOO = '${BAR'", vec!["exec.env-vars.FOO: Unbalanced curly braces"]),
        ("config-version = 2\nexec.shell = 'zsh'", vec!["exec.shell: Unknown key"]),
        ("config-version = 2\nkey-mapping.preset = 'azerty'", vec!["key-mapping.preset: Can't parse 'azerty'.\nPossible values: (qwerty|dvorak|colemak)"]),
        (
            "config-version = 2\n[key-mapping.key-notation-to-key-code]\nq = 'qw'\n' f' = 'f'",
            vec!["key-mapping.key-notation-to-key-code: ' f' is invalid key notation", "key-mapping.key-notation-to-key-code.q: 'qw' is invalid key code"],
        ),
        // windoz-only keys
        (
            "config-version = 2\n[mode.main.binding]\nalt-a = 'layout-preset spiral'",
            vec!["mode.main.binding.alt-a: Unknown layout preset 'spiral'. Defined presets: fullscreen, column, rows, custom"],
        ),
        (
            "config-version = 2\nlayout-presets = ['rows', 'spiral', 'rows']",
            vec![
                "layout-presets[1]: Unknown layout preset 'spiral'. Defined presets: fullscreen, column, rows, custom",
                "layout-presets[2]: Duplicated layout preset 'rows'",
            ],
        ),
        ("config-version = 2\n[layout-preset.custom]\nmain-ratio = 1.5", vec!["layout-preset.custom.main-ratio: main-ratio must be between 0 and 1 (exclusive), got 1.5"]),
        ("config-version = 2\n[layout-preset.wide]\nmain-ratio = 0.7", vec!["layout-preset.wide: 'kind' is mandatory key"]),
        ("config-version = 2\n[layout-preset.x]\nkind = 'spiral'", vec!["layout-preset.x.kind: Can't parse 'spiral'.\nPossible values: (fullscreen|column|rows|master-stack)"]),
        (
            "config-version = 2\n[layout-preset.x]\nkind = 'rows'\nmain-ratio = 0.5",
            vec!["layout-preset.x: 'main-ratio' and 'keep-main-size-when-alone' are only valid for kind = 'master-stack'"],
        ),
        ("config-version = 2\n[layout-preset.x]\nkind = 'rows'\ncolor = 'red'", vec!["layout-preset.x.color: Unknown key"]),
        ("config-version = 2\nremember-layout-presets = 'yes'", vec!["remember-layout-presets: Expected type is 'Bool'. But actual type is 'String'"]),
        ("config-version = 2\n[app-workspace-memory]\nroaming-apps = 'com.x'", vec!["app-workspace-memory.roaming-apps: Expected type is 'Array'. But actual type is 'String'"]),
        ("config-version = 2\n[app-workspace-memory]\nenable = true", vec!["app-workspace-memory.enable: Unknown key"]),
    ];
    for (src, expected) in cases {
        assert_eq!(errors(src), expected, "config:\n{src}");
    }
}

#[test]
fn toml_syntax_errors_and_version_rules() {
    let p = parse_config("true");
    assert_eq!(p.errors.len(), 1);
    assert_eq!(p.errors[0].key_path, "");
    assert!(
        p.errors[0].message.contains("line 1"),
        "{}",
        p.errors[0].message
    );
    assert_eq!(p.config, Config::fallback());

    // config-version 1: warning, persistent-workspaces forbidden and inferred from bindings
    let p = parse_config("persistent-workspaces = ['a']");
    assert_eq!(
        p.errors.iter().map(|e| e.to_string()).collect::<Vec<_>>(),
        vec!["persistent-workspaces: This config option is only available since 'config-version = 2'"]
    );
    let p = parse_config(
        "[mode.main.binding]\nalt-1 = 'workspace 1'\nalt-2 = 'workspace 2'\nalt-3 = ['workspace 3']\nalt-4 = ['workspace 4', 'focus left']\nalt-5 = 'move-node-to-workspace 5'\n[workspace-to-monitor-force-assignment]\nX = 'main'",
    );
    assert_eq!(p.errors, vec![]);
    assert_eq!(p.warnings.len(), 1);
    assert!(p.warnings[0]
        .message
        .contains("'config-version = 1' is outdated"));
    let mut ws = p.config.persistent_workspaces.clone();
    ws.sort();
    assert_eq!(ws, vec!["1", "2", "3", "4", "5", "X"]);

    // empty config: fallback values, main mode present
    let p = parse_config("config-version = 2");
    assert_eq!(p.errors, vec![]);
    assert_eq!(p.warnings, vec![]);
    assert!(p.config.modes.contains_key("main"));
    assert_eq!(p.config.accordion_padding, 30);
    assert_eq!(p.config.on_focused_monitor_changed, vec![]);

    // mode.main = {} drops bindings without error
    let c = parse_ok("config-version = 2\nmode.main = {}");
    assert!(c.modes["main"].bindings.is_empty());
}

#[test]
fn exec_key_mapping_and_presets() {
    let c = parse_ok("config-version = 2\nexec.inherit-env-vars = false");
    assert_eq!(
        c.exec,
        ExecConfig {
            inherit_env_vars: false,
            env_vars: BTreeMap::new()
        }
    );
    let c =
        parse_ok("config-version = 2\n[exec.env-vars]\nPATH = '${HOME}/bin:${PATH}'\nFOO = 'BAR'");
    assert!(c.exec.inherit_env_vars);
    assert_eq!(c.exec.env_vars["PATH"], "${HOME}/bin:${PATH}");
    assert_eq!(c.exec.env_vars["FOO"], "BAR");

    let c = parse_ok(
        "config-version = 2\n[key-mapping.key-notation-to-key-code]\nq = 'q'\nunicorn = 'u'\nraw = 0x24\n[mode.main.binding]\nalt-unicorn = 'workspace wonderland'\nalt-raw = 'workspace raw'",
    );
    assert_eq!(c.key_notation_to_key_code["unicorn"], kvk::U);
    assert_eq!(c.key_notation_to_key_code["raw"], kvk::RETURN);
    assert_eq!(
        binding(&c, "main", "alt-unicorn").hotkey,
        hk(Modifiers::ALT, kvk::U)
    );
    assert_eq!(
        binding(&c, "main", "alt-raw").hotkey,
        hk(Modifiers::ALT, kvk::RETURN)
    );

    let c = parse_ok("config-version = 2\nkey-mapping.preset = 'dvorak'\n[mode.main.binding]\nalt-quote = 'workspace 1'");
    assert_eq!(c.key_mapping_preset, KeyMappingPreset::Dvorak);
    assert_eq!(
        binding(&c, "main", "alt-quote").hotkey,
        hk(Modifiers::ALT, kvk::Q)
    );
    let c = parse_ok("config-version = 2\nkey-mapping.preset = 'colemak'\n[mode.main.binding]\nalt-f = 'workspace 1'");
    assert_eq!(
        binding(&c, "main", "alt-f").hotkey,
        hk(Modifiers::ALT, kvk::E)
    );

    // layout presets: override built-ins, define new ones, choose the cycle
    let c = parse_ok(
        "config-version = 2\nlayout-presets = ['custom', 'wide', 'fullscreen']\n[layout-preset.custom]\nmain-ratio = 0.5\n[layout-preset.wide]\nkind = 'master-stack'\nmain-ratio = 0.7\n[layout-preset.tall]\nkind = 'rows'\n[mode.main.binding]\nalt-t = 'layout-preset tall'",
    );
    assert_eq!(
        c.layout_presets,
        vec![
            LayoutPreset {
                name: "custom".into(),
                kind: PresetKind::MasterStack {
                    main_ratio: 0.5,
                    keep_main_size_when_alone: true
                }
            },
            LayoutPreset {
                name: "wide".into(),
                kind: PresetKind::MasterStack {
                    main_ratio: 0.7,
                    keep_main_size_when_alone: false
                }
            },
            LayoutPreset {
                name: "fullscreen".into(),
                kind: PresetKind::Fullscreen
            },
        ]
    );
    assert_eq!(c.layout_preset_definitions.len(), 6);
    assert_eq!(c.layout_preset("tall").unwrap().kind, PresetKind::Rows);
    // overriding a built-in without a cycle list keeps the four built-ins in the cycle
    let c = parse_ok("config-version = 2\n[layout-preset.custom]\nkeep-main-size-when-alone = false\n[layout-preset.extra]\nkind = 'column'");
    assert_eq!(
        c.layout_presets
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        vec!["fullscreen", "column", "rows", "custom"]
    );
    assert_eq!(
        c.layout_presets[3].kind,
        PresetKind::MasterStack {
            main_ratio: 0.6,
            keep_main_size_when_alone: false
        }
    );
}

#[test]
fn hotkeys_cover_every_documented_key_name() {
    let none = BTreeMap::new();
    let q = |n: &str| parse_hotkey(n, KeyMappingPreset::Qwerty, &none);
    // every key from the "All possible keys" comment of the user's config
    let mut names: Vec<String> = Vec::new();
    names.extend(('a'..='z').map(|c| c.to_string()));
    names.extend(('0'..='9').map(|c| c.to_string()));
    names.extend((0..=9).map(|i| format!("keypad{i}")));
    names.extend((1..=20).map(|i| format!("f{i}")));
    for n in [
        "minus",
        "equal",
        "period",
        "comma",
        "slash",
        "backslash",
        "quote",
        "semicolon",
        "backtick",
        "leftSquareBracket",
        "rightSquareBracket",
        "space",
        "enter",
        "esc",
        "backspace",
        "tab",
        "pageUp",
        "pageDown",
        "home",
        "end",
        "forwardDelete",
        "sectionSign",
        "keypadClear",
        "keypadDecimalMark",
        "keypadDivide",
        "keypadEnter",
        "keypadEqual",
        "keypadMinus",
        "keypadMultiply",
        "keypadPlus",
        "left",
        "down",
        "up",
        "right",
    ] {
        names.push(n.to_string());
    }
    let mut codes = std::collections::BTreeSet::new();
    for n in &names {
        let h = q(n).unwrap_or_else(|e| panic!("{n}: {e}"));
        assert_eq!(h.modifiers, Modifiers::empty());
        assert!(codes.insert(h.key_code), "duplicate key code for {n}");
    }
    assert_eq!(codes.len(), names.len());
    assert_eq!(names.len(), keys::QWERTY.len());

    // a few well-known kVK codes
    for (n, code) in [
        ("a", 0x00),
        ("s", 0x01),
        ("q", 0x0C),
        ("1", 0x12),
        ("0", 0x1D),
        ("enter", 0x24),
        ("tab", 0x30),
        ("space", 0x31),
        ("backtick", 0x32),
        ("backspace", 0x33),
        ("esc", 0x35),
        ("sectionSign", 0x0A),
        ("f1", 0x7A),
        ("f12", 0x6F),
        ("f20", 0x5A),
        ("keypad0", 0x52),
        ("keypadEnter", 0x4C),
        ("home", 0x73),
        ("forwardDelete", 0x75),
        ("left", 0x7B),
        ("right", 0x7C),
        ("down", 0x7D),
        ("up", 0x7E),
    ] {
        assert_eq!(q(n).unwrap().key_code, code, "{n}");
    }

    assert_eq!(
        q("cmd-alt-ctrl-shift-f19").unwrap(),
        hk(
            Modifiers::CMD | Modifiers::ALT | Modifiers::CTRL | Modifiers::SHIFT,
            kvk::F19
        )
    );
    assert_eq!(q("shift-alt-a").unwrap(), q("alt-shift-a").unwrap());
    assert_eq!(q("alt-minus").unwrap(), hk(Modifiers::ALT, kvk::MINUS));
    assert_eq!(
        q("aalt-j").unwrap_err(),
        "Can't parse modifiers in 'aalt-j' binding"
    );
    assert_eq!(
        q("alt-hh").unwrap_err(),
        "Can't parse the key in 'alt-hh' binding"
    );
    assert_eq!(q("").unwrap_err(), "Can't parse the key in '' binding");
    assert_eq!(
        q("alt-Left").unwrap_err(),
        "Can't parse the key in 'alt-Left' binding"
    );

    // presets remap letters/punctuation the way AeroSpace does; digits stay
    let d = |n: &str| {
        parse_hotkey(n, KeyMappingPreset::Dvorak, &none)
            .unwrap()
            .key_code
    };
    assert_eq!(d("quote"), kvk::Q);
    assert_eq!(d("comma"), kvk::W);
    assert_eq!(d("o"), kvk::S);
    assert_eq!(d("s"), kvk::SEMICOLON);
    assert_eq!(d("z"), kvk::SLASH);
    assert_eq!(d("slash"), kvk::LEFT_BRACKET);
    assert_eq!(d("leftSquareBracket"), kvk::MINUS);
    assert_eq!(d("1"), kvk::N1);
    let cm = |n: &str| {
        parse_hotkey(n, KeyMappingPreset::Colemak, &none)
            .unwrap()
            .key_code
    };
    assert_eq!(cm("f"), kvk::E);
    assert_eq!(cm("o"), kvk::SEMICOLON);
    assert_eq!(cm("k"), kvk::N);
    assert_eq!(cm("a"), kvk::A);
    // overrides win over the preset
    let ov = BTreeMap::from([("h".to_string(), kvk::LEFT_ARROW)]);
    assert_eq!(
        parse_hotkey("alt-h", KeyMappingPreset::Qwerty, &ov)
            .unwrap()
            .key_code,
        kvk::LEFT_ARROW
    );
    assert_eq!(
        keys::describe_hotkey(&q("shift-cmd-ctrl-alt-a").unwrap()),
        "alt-ctrl-cmd-shift-a"
    );
}

#[test]
fn config_query() {
    let src = USER_AEROSPACE;
    assert_eq!(query(src, "mode", false, true).unwrap(), "main\nservice");
    assert_eq!(
        query(src, "mode.main.binding.alt-1", false, false).unwrap(),
        "workspace 1"
    );
    assert_eq!(
        query(src, "mode.service.binding.esc", false, false).unwrap(),
        "reload-config; mode main"
    );
    assert_eq!(
        query(src, "mode.main.binding.alt-ctrl-m", false, false).unwrap(),
        "exec-and-forget ~/.config/aerospace/scripts/cycle-layout.sh custom"
    );
    assert_eq!(
        query(src, "mode.service.binding.esc", true, false).unwrap(),
        "\"reload-config; mode main\""
    );
    assert_eq!(query(src, ".", false, true).unwrap(), "mode");
    assert_eq!(query(src, ".", true, true).unwrap(), "[\n  \"mode\"\n]");
    let json = query(src, "mode.service.binding", true, false).unwrap();
    assert!(json.starts_with("{\n  \"alt-shift-h\" : \"join-with left; exec-and-forget ~/.config/aerospace/scripts/cycle-layout.sh forget; mode main\",\n"), "{json}");
    let keys = query(src, "mode.main.binding", false, true).unwrap();
    assert_eq!(keys.lines().count(), 81);
    assert!(keys.lines().next() == Some("alt-1"));

    assert_eq!(
        query(src, ".", false, false).unwrap_err(),
        "Complicated objects can be printed only with --json flag. Alternatively, you can try to inspect keys of the object with --keys flag"
    );
    assert_eq!(
        query(src, "", false, false).unwrap_err(),
        "Invalid empty key"
    );
    assert_eq!(
        query(src, "mode..main", false, false).unwrap_err(),
        "Invalid key 'mode..main'"
    );
    assert_eq!(
        query(src, "mode.", false, false).unwrap_err(),
        "Invalid key 'mode.'"
    );
    assert_eq!(
        query(src, "gaps", false, false).unwrap_err(),
        "No value at key token 'gaps'"
    );
    assert_eq!(
        query(src, "mode.main.binding.alt-1.x", false, false).unwrap_err(),
        "Can't dereference scalar value 'workspace 1'"
    );
    assert_eq!(
        query(src, "mode.main.binding.alt-1", false, true).unwrap_err(),
        "--keys flag cannot be applied to scalar object 'workspace 1'"
    );

    assert_eq!(
        major_keys(src),
        vec![".", "mode", "mode.main.binding", "mode.service.binding"]
    );
    let all = all_keys(src);
    assert_eq!(
        &all[..5],
        &[
            ".",
            "mode",
            "mode.main",
            "mode.main.binding",
            "mode.main.binding.alt-1"
        ]
    );
    assert_eq!(all.len(), 2 + 2 * 2 + 81 + 8);
    assert_eq!(all_keys("config-version = 2"), vec![".", "mode"]);
}

#[test]
fn config_path_lookup() {
    let base = std::env::temp_dir().join(format!("windoz-config-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join(".config/windoz")).unwrap();
    assert_eq!(find_config_path(&base).unwrap(), None);
    std::fs::write(base.join(".windoz.toml"), "").unwrap();
    assert_eq!(
        find_config_path(&base).unwrap(),
        Some(base.join(".windoz.toml"))
    );
    std::fs::write(base.join(".config/windoz/windoz.toml"), "").unwrap();
    let e = find_config_path(&base).unwrap_err();
    assert!(e
        .message
        .starts_with("Ambiguous config error. Several configs found:\n"));
    std::fs::remove_file(base.join(".windoz.toml")).unwrap();
    assert_eq!(
        find_config_path(&base).unwrap(),
        Some(base.join(".config/windoz/windoz.toml"))
    );
    // the AeroSpace config is never picked up
    std::fs::write(base.join(".aerospace.toml"), "").unwrap();
    std::fs::remove_file(base.join(".config/windoz/windoz.toml")).unwrap();
    assert_eq!(find_config_path(&base).unwrap(), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn orientation_resolution() {
    use windoz_types::Orientation;
    assert_eq!(
        resolve_orientation(&DefaultOrientation::Auto, 1920.0, 1080.0),
        Orientation::Horizontal
    );
    assert_eq!(
        resolve_orientation(&DefaultOrientation::Auto, 1080.0, 1920.0),
        Orientation::Vertical
    );
    assert_eq!(
        resolve_orientation(&DefaultOrientation::Vertical, 1920.0, 1080.0),
        Orientation::Vertical
    );
}

/// Regression: windoz's built-in workspace memory must not depend on opting in. A config with
/// none of the windoz-only keys (like the AeroSpace default) gets them all on; explicit `false`
/// still turns them off.
#[test]
fn windoz_memory_features_default_on() {
    for src in [
        DEFAULT_CONFIG_TOML,
        "config-version = 2\n[mode.main.binding]\n",
    ] {
        let parsed = parse_config(src);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        let c = parsed.config;
        assert!(c.restore_workspaces_on_startup);
        assert!(c.remember_monitor_setups);
        assert!(c.remember_layout_presets);
        assert!(c.ignore_offscreen_windows);
        assert!(c.app_workspace_memory.enabled);
    }
    assert!(Config::default().restore_workspaces_on_startup);

    let off = parse_config(
        "config-version = 2\nrestore-workspaces-on-startup = false\n[app-workspace-memory]\nroaming-apps = []\n[mode.main.binding]\n",
    );
    assert!(off.errors.is_empty(), "{:?}", off.errors);
    assert!(!off.config.restore_workspaces_on_startup);
    assert!(
        off.config.app_workspace_memory.enabled,
        "table without `enabled` keeps the default"
    );
}

#[test]
fn set_top_level_bool_keeps_comments_and_layout() {
    let src = "# my config\nconfig-version = 2\n\n# Start at login\nstart-at-login = false # inline\n\n[mode.main.binding]\n    alt-1 = 'workspace 1'\n";
    let out = set_top_level_bool(src, "start-at-login", true).unwrap();
    assert_eq!(
        out,
        src.replace("start-at-login = false", "start-at-login = true")
    );
    assert!(parse_config(&out).config.start_at_login);

    let added = set_top_level_bool(
        "config-version = 2\n[mode.main.binding]\n",
        "start-at-login",
        true,
    )
    .unwrap();
    let parsed = parse_config(&added);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert!(parsed.config.start_at_login);

    let fixture = include_str!("../../../fixtures/user-config/windoz.toml");
    let on = set_top_level_bool(fixture, "start-at-login", true).unwrap();
    assert_eq!(on.lines().count(), fixture.lines().count());
    assert!(parse_config(&on).config.start_at_login);
}
