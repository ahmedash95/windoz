//! Single-monitor refresh-session behaviour and core commands.

mod common;

use common::*;
use windoz_command::SubscribeEvent;
use windoz_core::{CommandContext, Notice};
use windoz_types::{Effect, PlatformEvent, Rect};

fn three_windows() -> Harness {
    let mut h = Harness::with_config(SIMPLE_CONFIG);
    h.start(
        vec![laptop()],
        vec![
            app(100, "com.mitchellh.ghostty", "Ghostty"),
            app(200, "com.google.Chrome", "Google Chrome"),
        ],
        vec![
            win(1, 100, "term"),
            win(2, 200, "chrome"),
            win(3, 100, "term 2"),
        ],
        Some(1),
    );
    h
}

#[test]
fn startup_tiles_existing_windows_with_gaps() {
    let h = three_windows();
    let vf = laptop().visible_frame;
    let mut frames: Vec<Rect> = (1..=3).map(|i| h.frame(i)).collect();
    frames.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap());
    // h_tiles with 10pt outer and inner gaps, 1pt shorter like AeroSpace.
    assert_eq!(frames[0].x, 10.0);
    assert_eq!(frames[0].y, vf.y + 10.0);
    assert!(
        (frames[2].max_x() - (vf.max_x() - 10.0)).abs() <= 1.0,
        "{frames:?}"
    );
    for w in frames.windows(2) {
        assert!(
            (w[1].x - w[0].max_x() - 10.0).abs() <= 1.0,
            "inner gap: {frames:?}"
        );
        // AeroSpace takes half an inner gap from each side that has a neighbour.
        assert!((w[0].width - w[1].width).abs() <= 5.0);
    }
    for f in &frames {
        assert!(inside(f, &vf), "{f:?} outside {vf:?}");
        assert!((f.height - (vf.height - 1.0 - 20.0)).abs() <= 1.0);
    }
}

#[test]
fn first_snapshot_is_required_before_managing() {
    let mut h = Harness::with_config(SIMPLE_CONFIG);
    let out = h.event(PlatformEvent::WindowCreated(win(9, 1, "x")));
    assert!(out.effects.is_empty());
    assert!(h.wm.window_workspace(9).is_none());
}

#[test]
fn startup_registers_main_mode_hotkeys_and_status() {
    let h = Harness::with_config(SIMPLE_CONFIG);
    assert!(h.is_registered("alt-h"));
    assert!(h.is_registered("alt-shift-semicolon"));
    assert!(!h.is_registered("esc"));
    assert!(h
        .notices
        .iter()
        .any(|n| matches!(n, Notice::Status { mode, .. } if mode == "main")));
}

#[test]
fn list_windows_default_format_and_sorting() {
    let mut h = three_windows();
    let out = h.ok("list-windows --all");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3);
    // Sorted by app name, then title; right-padded columns.
    assert_eq!(lines[0], "1 | Ghostty       | term");
    assert_eq!(lines[1], "3 | Ghostty       | term 2");
    assert_eq!(lines[2], "2 | Google Chrome | chrome");
    assert_eq!(h.ok("list-windows --all --count"), "3");
}

#[test]
fn list_windows_json_and_filters() {
    let mut h = three_windows();
    let json = h.ok("list-windows --workspace focused --pid 200 --json --format '%{window-id} %{app-name} %{workspace}'");
    assert!(json.contains("\"window-id\" : 2"), "{json}");
    assert!(json.contains("\"app-name\" : \"Google Chrome\""), "{json}");
    assert!(!json.contains("\"window-id\" : 1"));
    let out = h
        .ok("list-windows --monitor 1 --app-bundle-id com.mitchellh.ghostty --format %{window-id}");
    assert_eq!(out, "1\n3");
    let bad = h.cli("list-windows --monitor 3 --count");
    assert_eq!(bad.exit_code, 2);
    assert!(
        bad.stderr.contains("Invalid monitor ID: 3"),
        "{}",
        bad.stderr
    );
}

#[test]
fn list_windows_focused_and_layout_vars() {
    let mut h = three_windows();
    let out = h.ok("list-windows --focused --format '%{window-id}|%{window-layout}|%{workspace}|%{monitor-id}|%{monitor-is-main}|%{workspace-is-focused}'");
    assert_eq!(out, "1|h_tiles|1|1|true|true");
}

#[test]
fn list_workspaces_and_monitors() {
    let mut h = three_windows();
    assert_eq!(h.ok("list-workspaces --focused"), "1");
    assert_eq!(h.ok("list-workspaces --all"), "1");
    assert_eq!(h.ok("list-monitors"), "1 | Built-in Retina Display");
    assert_eq!(
        h.ok("list-monitors --focused --format %{monitor-appkit-nsscreen-screens-id}"),
        "1"
    );
    assert_eq!(
        h.ok("list-workspaces --all --format '%{workspace}-%{workspace-is-visible}-%{workspace-root-container-layout}'"),
        "1-true-h_tiles"
    );
    assert_eq!(h.ok("list-workspaces --monitor focused --empty no"), "1");
    assert_eq!(h.ok("list-workspaces --monitor focused --empty"), "");
}

#[test]
fn list_apps() {
    let mut h = three_windows();
    let out = h.ok("list-apps");
    assert_eq!(
        out,
        "100 | com.mitchellh.ghostty | Ghostty\n200 | com.google.Chrome     | Google Chrome"
    );
    assert_eq!(h.ok("list-apps --macos-native-hidden --count"), "0");
}

#[test]
fn new_window_tiles_next_to_focused_and_close_retiles() {
    let mut h = three_windows();
    h.ok("focus --window-id 1");
    let before = h.dfs("1");
    assert_eq!(before.len(), 3);
    h.open(win(4, 200, "chrome 2"));
    let after = h.dfs("1");
    let i1 = after.iter().position(|w| *w == 1).unwrap();
    assert_eq!(
        after[i1 + 1],
        4,
        "new window goes right after the focused one: {after:?}"
    );
    let w4 = h.frame(4).width;
    h.close(4);
    assert_eq!(h.dfs("1").len(), 3);
    assert!(
        h.frame(1).width > w4 + 50.0,
        "windows grow back after close"
    );
}

#[test]
fn own_frame_changes_are_ignored_but_app_changes_are_reverted_once() {
    let mut h = three_windows();
    let f = h.frame(2);
    let out = h.event(PlatformEvent::WindowFrameChanged {
        id: 2,
        frame: f,
        mouse_down: false,
    });
    assert!(
        out.effects.is_empty(),
        "echo of our own frame: {:?}",
        out.effects
    );
    let moved = Rect::new(f.x + 30.0, f.y, f.width - 30.0, f.height);
    h.windows.get_mut(&2).unwrap().frame = moved;
    let out = h.event(PlatformEvent::WindowFrameChanged {
        id: 2,
        frame: moved,
        mouse_down: false,
    });
    assert!(
        out.effects.contains(&Effect::SetFrame { id: 2, frame: f }),
        "re-tiled: {:?}",
        out.effects
    );
    // The app insists: we don't fight forever.
    let out = h.event(PlatformEvent::WindowFrameChanged {
        id: 2,
        frame: moved,
        mouse_down: false,
    });
    assert!(out
        .effects
        .iter()
        .all(|e| !matches!(e, Effect::SetFrame { id: 2, .. })));
}

#[test]
fn dialogs_float_and_popups_are_ignored() {
    let mut h = three_windows();
    h.open(dialog(5, 100, "Preferences"));
    h.open(windoz_types::WindowInfo {
        kind: windoz_types::WindowKind::Popup,
        ..win(6, 100, "tooltip")
    });
    assert_eq!(h.ok("list-windows --all --count"), "4");
    assert_eq!(
        h.ok("list-windows --monitor all --pid 100 --format '%{window-id} %{window-layout}'"),
        "5 floating\n1 h_tiles\n3 h_tiles"
    );
    assert_eq!(h.dfs("1").len(), 3);
}

#[test]
fn workspace_switch_hides_windows_in_corner_and_back() {
    let mut h = three_windows();
    let shown = h.frame(1);
    h.ok("workspace 2");
    assert_eq!(h.focused_ws(), "2");
    for id in 1..=3 {
        assert!(h.is_hidden(id), "window {id} at {:?}", h.frame(id));
        let f = h.frame(id);
        // ~1px left on screen at the bottom-right corner.
        assert_eq!(f.x, laptop().visible_frame.max_x() - 1.0);
    }
    assert_eq!(h.ok("list-workspaces --all"), "1\n2");
    h.ok("workspace 1");
    assert_eq!(h.frame(1), shown);
    // Workspace 2 is empty and invisible again: garbage collected.
    assert_eq!(h.ok("list-workspaces --all"), "1");
}

#[test]
fn workspace_noop_and_fail_if_noop() {
    let mut h = three_windows();
    let r = h.cli("workspace 1");
    assert_eq!(r.exit_code, 0);
    assert_eq!(
        r.stderr,
        "Workspace '1' is already focused. Tip: use --fail-if-noop to exit with non-zero code"
    );
    assert_eq!(h.cli("workspace --fail-if-noop 1").exit_code, 2);
    h.ok("workspace 2");
    h.ok("workspace --auto-back-and-forth 2");
    assert_eq!(h.focused_ws(), "1");
}

#[test]
fn workspace_back_and_forth_and_focus_back_and_forth() {
    let mut h = three_windows();
    assert_eq!(h.cli("workspace-back-and-forth").exit_code, 2);
    h.ok("workspace 5");
    h.ok("workspace-back-and-forth");
    assert_eq!(h.focused_ws(), "1");
    h.ok("workspace-back-and-forth");
    assert_eq!(h.focused_ws(), "5");
    h.ok("workspace 1");
    h.ok("focus --window-id 2");
    h.ok("focus --window-id 3");
    h.ok("focus-back-and-forth");
    assert_eq!(h.focused_win(), Some(2));
}

#[test]
fn move_node_to_workspace_and_follow() {
    let mut h = three_windows();
    h.ok("focus --window-id 2");
    h.ok("move-node-to-workspace 3");
    assert_eq!(h.workspace_of(2).as_deref(), Some("3"));
    assert!(h.is_hidden(2));
    assert_eq!(h.focused_ws(), "1");
    let r = h.cli("move-node-to-workspace --window-id 2 3");
    assert_eq!(r.stderr, "Window '2' already belongs to workspace '3'. Tip: use --fail-if-noop to exit with non-zero code");
    assert_eq!(
        h.cli("move-node-to-workspace --fail-if-noop --window-id 2 3")
            .exit_code,
        2
    );
    h.ok("move-node-to-workspace --focus-follows-window --window-id 3 3");
    assert_eq!(h.focused_ws(), "3");
    assert_eq!(h.focused_win(), Some(3));
    assert!(!h.is_hidden(2));
}

#[test]
fn workspace_next_prev_wrap_and_stdin() {
    let mut h = three_windows();
    h.ok("move-node-to-workspace --window-id 2 3");
    h.ok("move-node-to-workspace --window-id 3 7");
    assert_eq!(h.ok("list-workspaces --monitor focused"), "1\n3\n7");
    h.ok("workspace next");
    assert_eq!(h.focused_ws(), "3");
    h.ok("workspace next");
    assert_eq!(h.focused_ws(), "7");
    let r = h.cli("workspace next");
    assert_eq!(r.exit_code, 2);
    assert_eq!(r.stderr, "Reached the end of the supplied workspaces list");
    h.ok("workspace --wrap-around next");
    assert_eq!(h.focused_ws(), "1");
    let r = h.cli_ctx(
        "workspace --stdin prev",
        CommandContext {
            stdin: Some("a b 1".into()),
            ..Default::default()
        },
    );
    assert_eq!(r.exit_code, 0, "{r:?}");
    assert_eq!(h.focused_ws(), "b");
}

#[test]
fn focus_directions_and_boundaries() {
    let mut h = three_windows();
    let order = h.dfs("1");
    h.ok(&format!("focus --window-id {}", order[0]));
    h.ok("focus right");
    assert_eq!(h.focused_win(), Some(order[1]));
    h.ok("focus right");
    h.ok("focus right"); // stop at the boundary
    assert_eq!(h.focused_win(), Some(order[2]));
    assert_eq!(h.cli("focus --boundaries-action fail right").exit_code, 2);
    h.ok("focus --boundaries-action wrap-around-the-workspace right");
    assert_eq!(h.focused_win(), Some(order[0]));
    h.ok("focus dfs-next");
    assert_eq!(h.focused_win(), Some(order[1]));
    h.ok("focus --dfs-index 2");
    assert_eq!(h.focused_win(), Some(order[2]));
    let r = h.cli("focus --dfs-index 9");
    assert_eq!(
        (r.exit_code, r.stderr.as_str()),
        (2, "Can't find window with DFS index 9")
    );
    let r = h.cli("focus --window-id 4242");
    assert_eq!(
        (r.exit_code, r.stderr.as_str()),
        (2, "Can't find window with ID 4242")
    );
}

#[test]
fn focus_emits_native_focus_effect() {
    let mut h = three_windows();
    h.clear();
    h.ok("focus --window-id 2");
    assert!(h.effects.contains(&Effect::FocusWindow { id: 2 }));
}

#[test]
fn native_focus_change_switches_workspace() {
    let mut h = three_windows();
    h.ok("move-node-to-workspace --window-id 3 4");
    h.focus_native(3);
    assert_eq!(h.focused_ws(), "4");
    assert!(!h.is_hidden(3));
    assert!(h.is_hidden(1));
}

#[test]
fn layout_toggles_between_values() {
    let mut h = three_windows();
    h.ok("layout tiles horizontal vertical");
    assert_eq!(
        h.ok("list-workspaces --focused --format %{workspace-root-container-layout}"),
        "v_tiles"
    );
    h.ok("layout tiles horizontal vertical");
    assert_eq!(
        h.ok("list-workspaces --focused --format %{workspace-root-container-layout}"),
        "h_tiles"
    );
    h.ok("layout accordion horizontal vertical");
    assert_eq!(
        h.ok("list-workspaces --focused --format %{workspace-root-container-layout}"),
        "h_accordion"
    );
    let r = h.cli("layout --fail-if-noop h_accordion");
    assert_eq!(r.exit_code, 2);
    let r = h.cli("layout h_accordion");
    assert_eq!(r.stderr, "Already in the requested h_accordion mode. Tip: use --fail-if-noop to exit with non-zero exit code");
    // Accordion with padding 0: every window covers the whole area.
    let f1 = h.frame(1);
    assert_eq!(h.frame(2), f1);
}

#[test]
fn layout_floating_tiling_toggle() {
    let mut h = three_windows();
    h.ok("focus --window-id 2");
    h.ok("layout floating tiling");
    assert_eq!(
        h.ok("list-windows --focused --format %{window-layout}"),
        "floating"
    );
    assert_eq!(h.dfs("1").len(), 2);
    h.ok("layout floating tiling");
    assert_eq!(
        h.ok("list-windows --focused --format %{window-layout}"),
        "h_tiles"
    );
    assert_eq!(h.dfs("1").len(), 3);
}

#[test]
fn resize_join_flatten_balance_split() {
    let mut h = three_windows();
    let order = h.dfs("1");
    h.ok(&format!("focus --window-id {}", order[0]));
    let w0 = h.frame(order[0]).width;
    h.ok("resize smart +50");
    assert!(
        (h.frame(order[0]).width - (w0 + 50.0)).abs() <= 2.0,
        "{} vs {}",
        h.frame(order[0]).width,
        w0
    );
    h.ok("balance-sizes");
    assert!((h.frame(order[0]).width - w0).abs() <= 1.0);
    h.ok("join-with right");
    let dump = h.wm.workspace_tree_dump("1").unwrap();
    assert!(dump.contains("v_tiles"), "{dump}");
    h.ok("flatten-workspace-tree");
    let dump = h.wm.workspace_tree_dump("1").unwrap();
    assert!(!dump.contains("v_tiles"), "{dump}");
    let r = h.cli("split horizontal");
    assert_eq!(r.exit_code, 2);
    assert!(r.stderr.starts_with("'split' has no effect"));
    let r = h.cli("join-with up");
    assert_eq!(
        (r.exit_code, r.stderr.as_str()),
        (2, "No windows in the specified direction")
    );
}

#[test]
fn move_and_swap() {
    let mut h = three_windows();
    let order = h.dfs("1");
    h.ok(&format!("focus --window-id {}", order[0]));
    h.ok("move right");
    assert_eq!(h.dfs("1"), vec![order[1], order[0], order[2]]);
    h.ok("swap dfs-next");
    assert_eq!(h.dfs("1"), vec![order[1], order[2], order[0]]);
    assert_eq!(h.focused_win(), Some(order[0]));
    assert_eq!(h.cli("swap dfs-next").exit_code, 2);
    h.ok("swap dfs-next --wrap-around");
    assert_eq!(h.dfs("1"), vec![order[0], order[2], order[1]]);
    // move up creates an implicit container
    h.ok("move up");
    let dump = h.wm.workspace_tree_dump("1").unwrap();
    assert!(dump.starts_with("v_tiles"), "{dump}");
}

#[test]
fn fullscreen_command() {
    let mut h = three_windows();
    h.ok("focus --window-id 2");
    h.ok("fullscreen");
    assert_eq!(
        h.ok("list-windows --focused --format %{window-is-fullscreen}"),
        "true"
    );
    let vf = laptop().visible_frame;
    let f = h.frame(2);
    assert_eq!(f.x, 10.0);
    assert!((f.width - (vf.width - 20.0)).abs() <= 1.0);
    assert!(h.effects.contains(&Effect::RaiseWindow { id: 2 }));
    let r = h.cli("fullscreen on");
    assert_eq!(
        r.stderr,
        "Already fullscreen. Tip: use --fail-if-noop to exit with non-zero code"
    );
    h.ok("fullscreen off");
    assert_eq!(
        h.ok("list-windows --focused --format %{window-is-fullscreen}"),
        "false"
    );
}

#[test]
fn close_and_quit_if_last_window() {
    let mut h = three_windows();
    h.clear();
    h.ok("close --window-id 2 --quit-if-last-window");
    assert!(h.effects.contains(&Effect::QuitApp { pid: 200 }));
    h.ok("close --window-id 3 --quit-if-last-window");
    assert!(h.effects.contains(&Effect::CloseWindow { id: 3 }));
    assert_eq!(h.ok("list-windows --all --count"), "1");
}

#[test]
fn close_all_windows_but_current() {
    let mut h = three_windows();
    h.ok("focus --window-id 3");
    h.clear();
    h.ok("close-all-windows-but-current");
    assert!(h.effects.contains(&Effect::CloseWindow { id: 1 }));
    assert!(h.effects.contains(&Effect::CloseWindow { id: 2 }));
    assert_eq!(h.ok("list-windows --all --format %{window-id}"), "3");
}

#[test]
fn minimize_and_deminimize() {
    let mut h = three_windows();
    h.ok("focus --window-id 2");
    h.clear();
    h.ok("macos-native-minimize");
    assert!(h.effects.contains(&Effect::MinimizeWindow { id: 2 }));
    assert_eq!(h.dfs("1").len(), 2);
    assert_eq!(
        h.ok("list-windows --all --count"),
        "2",
        "minimized windows aren't on a workspace"
    );
    h.event(PlatformEvent::WindowDeminimized { id: 2 });
    assert_eq!(h.dfs("1").len(), 3);
    h.event(PlatformEvent::WindowMinimized { id: 3 });
    assert_eq!(h.dfs("1").len(), 2);
}

#[test]
fn hidden_app_and_native_fullscreen_leave_the_tree() {
    let mut h = three_windows();
    h.event(PlatformEvent::AppHidden { pid: 100 });
    assert_eq!(h.dfs("1"), vec![2]);
    assert_eq!(
        h.ok("list-windows --monitor all --pid 100 --format %{window-layout}"),
        "macos_native_window_of_hidden_app\nmacos_native_window_of_hidden_app"
    );
    h.event(PlatformEvent::AppShown { pid: 100 });
    assert_eq!(h.dfs("1").len(), 3);
    h.event(PlatformEvent::WindowNativeFullscreenChanged {
        id: 2,
        fullscreen: true,
    });
    assert_eq!(
        h.ok("list-windows --monitor all --pid 200 --format %{window-layout}"),
        "macos_native_fullscreen"
    );
    assert_eq!(h.dfs("1").len(), 2);
    h.event(PlatformEvent::WindowNativeFullscreenChanged {
        id: 2,
        fullscreen: false,
    });
    assert_eq!(h.dfs("1").len(), 3);
}

#[test]
fn automatically_unhide_hidden_apps() {
    let cfg = format!("automatically-unhide-macos-hidden-apps = true\n{SIMPLE_CONFIG}");
    let mut h = Harness::with_config(&cfg);
    h.start(
        vec![laptop()],
        vec![app(100, "a", "A")],
        vec![win(1, 100, "a")],
        Some(1),
    );
    let out = h.event(PlatformEvent::AppHidden { pid: 100 });
    assert!(out.effects.contains(&Effect::UnhideApp { pid: 100 }));
    assert_eq!(h.dfs("1"), vec![1]);
}

#[test]
fn echo_test_and_eval() {
    let mut h = three_windows();
    h.ok("focus --window-id 2");
    assert_eq!(h.ok("echo -- %{app-name} %{window-id}"), "Google Chrome\n2");
    assert_eq!(
        h.ok("echo -- '%{app-name} %{window-id}'"),
        "Google Chrome 2"
    );
    assert_eq!(
        h.cli("test %{app-bundle-id} = com.google.Chrome").exit_code,
        0
    );
    assert_eq!(h.cli("test %{app-name} ~= chrome").exit_code, 0);
    assert_eq!(h.cli("test %{window-id} = 3").exit_code, 1);
    assert_eq!(h.cli("test-not %{window-id} = 3").exit_code, 0);
    let r = h.cli("test %{window-id} = abc");
    assert_eq!(
        (r.exit_code, r.stderr.as_str()),
        (2, "Can't convert String 'abc' to Int")
    );
    let r = h.cli("test %{window-is-fullscreen} ~= x");
    assert_eq!(r.exit_code, 2);
    let r = h.cli("eval 'echo -- a; false || echo -- b && echo -- c'");
    assert_eq!((r.exit_code, r.stdout.as_str()), (0, "a\nb\nc"));
    let r = h.cli("eval 'echo -- 3 7 | workspace --stdin --wrap-around next'");
    assert_eq!(r.exit_code, 0, "{r:?}");
    assert_eq!(h.focused_ws(), "3");
    let r = h.cli("eval 'echo a'");
    assert_eq!(r.exit_code, 2);
    assert!(r.stderr.contains("Expected: --"), "{r:?}");
    assert_eq!(h.cli("false").exit_code, 2);
    assert_eq!(h.cli("true").exit_code, 0);
}

#[test]
fn echo_on_empty_workspace() {
    let mut h = three_windows();
    h.ok("workspace 9");
    assert_eq!(h.ok("echo -- %{workspace}"), "9");
    let r = h.cli("echo -- %{window-id}");
    assert_eq!(
        (r.exit_code, r.stderr.as_str()),
        (2, "No window is focused")
    );
}

#[test]
fn env_context_precedence() {
    let mut h = three_windows();
    h.ok("focus --window-id 1");
    let ctx = CommandContext {
        window_id: Some(2),
        workspace: None,
        stdin: None,
    };
    assert_eq!(h.cli_ctx("echo -- %{window-id}", ctx.clone()).stdout, "2");
    // --window-id flag beats the env
    assert_eq!(
        h.cli_ctx("echo --window-id 3 -- %{window-id}", ctx).stdout,
        "3"
    );
    let r = h.cli_ctx(
        "echo -- %{window-id}",
        CommandContext {
            window_id: Some(77),
            ..Default::default()
        },
    );
    assert_eq!(
        r.stderr,
        "Invalid <window-id> 77 specified in AEROSPACE_WINDOW_ID env variable"
    );
    let r = h.cli_ctx(
        "echo -- %{workspace}",
        CommandContext {
            workspace: Some("6".into()),
            ..Default::default()
        },
    );
    assert_eq!(r.stdout, "6");
}

#[test]
fn exec_and_forget_env() {
    let mut h = three_windows();
    h.clear();
    let cmd = windoz_command::Command::ExecAndForget {
        script: "echo hi".into(),
    };
    let _ = cmd;
    // Through a binding-like path: eval isn't allowed to exec in AeroSpace, use run via trigger.
    let r = h.cli_ctx(
        "run-callback on-focus-changed",
        CommandContext {
            window_id: Some(2),
            ..Default::default()
        },
    );
    assert_eq!(r.exit_code, 0);
    let vars = h.ok("list-exec-env-vars");
    assert!(
        vars.contains("PATH=/opt/homebrew/bin:/opt/homebrew/sbin:/usr/bin:/bin"),
        "{vars}"
    );
}

#[test]
fn modes_and_hotkeys() {
    let mut h = three_windows();
    h.press("alt-shift-semicolon");
    assert_eq!(h.wm.mode().as_deref(), Some("service"));
    assert!(h.is_registered("esc"));
    assert!(!h.is_registered("alt-h"));
    assert_eq!(h.ok("list-modes --current"), "service");
    assert_eq!(h.ok("list-modes"), "main\nservice");
    assert_eq!(h.ok("list-modes --count"), "2");
    assert!(h
        .broadcasts(SubscribeEvent::ModeChanged)
        .contains(&r#"{"_event":"mode-changed","mode":"service"}"#.to_string()));
    h.press("esc");
    assert_eq!(h.wm.mode().as_deref(), Some("main"));
    let r = h.cli("mode nope");
    assert_eq!(r.exit_code, 2);
    let r = h.cli("trigger-binding --mode main alt-2");
    assert_eq!(r.exit_code, 0);
    assert_eq!(h.focused_ws(), "2");
    let r = h.cli("trigger-binding --mode main alt-q");
    assert_eq!(r.stderr, "Binding 'alt-q' is not presented in mode 'main'");
    let r = h.cli("trigger-binding --mode nope alt-q");
    assert_eq!(
        r.stderr,
        "Mode 'nope' doesn't exist. Available modes: main,service"
    );
}

#[test]
fn stale_hotkey_ids_are_ignored() {
    let mut h = three_windows();
    let old = h.hotkeys.clone();
    h.press("alt-shift-semicolon");
    let (id, _) = old
        .iter()
        .find(|(_, hk)| {
            *hk == windoz_config::keys::parse_hotkey(
                "alt-2",
                windoz_config::KeyMappingPreset::Qwerty,
                &Default::default(),
            )
            .unwrap()
        })
        .copied()
        .unwrap();
    h.event(PlatformEvent::Hotkey { id });
    assert_eq!(h.focused_ws(), "1");
}

#[test]
fn enable_off_unhides_everything_and_blocks_commands() {
    let mut h = three_windows();
    h.ok("move-node-to-workspace --window-id 3 4");
    assert!(h.is_hidden(3));
    h.clear();
    h.ok("enable off");
    assert!(!h.is_hidden(3), "disabled: all windows back on screen");
    assert!(h.effects.contains(&Effect::RegisterHotkeys(vec![])));
    let r = h.cli("list-windows --all");
    assert_eq!(r.exit_code, 2);
    assert!(r.stderr.contains("server is disabled"));
    let r = h.cli("enable off");
    assert_eq!(r.exit_code, 0);
    assert_eq!(
        r.stderr,
        "Already disabled. Tip: use --fail-if-noop to exit with non-zero code"
    );
    h.ok("enable toggle");
    assert!(h.wm.is_enabled());
    assert!(h.is_hidden(3));
    assert!(h.is_registered("alt-h"));
}

#[test]
fn reload_config_keeps_old_config_on_errors() {
    let mut h = three_windows();
    write_config(&h.home, "gaps.inner.horizontal = 'oops'\nbogus-key = 1\n");
    h.clear();
    let r = h.cli("reload-config --no-gui");
    assert_eq!(r.exit_code, 2);
    assert!(!r.stdout.is_empty());
    assert!(h
        .notices
        .iter()
        .any(|n| matches!(n, Notice::ConfigErrors { no_gui: true, .. })));
    assert!(h.is_registered("alt-h"), "old config still active");
    // Dry run of a valid config doesn't apply it.
    write_config(
        &h.home,
        &SIMPLE_CONFIG.replace("gaps.outer.left = 10", "gaps.outer.left = 40"),
    );
    h.ok("reload-config --dry-run");
    let first = h.dfs("1")[0];
    assert_eq!(h.frame(first).x, 10.0);
    h.ok("reload-config");
    assert_eq!(h.frame(first).x, 40.0);
}

#[test]
fn config_queries() {
    let mut h = three_windows();
    assert_eq!(h.ok("config --get mode --keys"), "main\nservice");
    let path = h.ok("config --config-path");
    assert!(path.ends_with(".config/windoz/windoz.toml"), "{path}");
    assert!(h
        .ok("config --get mode.main.binding.alt-1")
        .contains("workspace 1"));
}

#[test]
fn volume_effect_and_hud() {
    let mut h = three_windows();
    h.clear();
    h.ok("volume up");
    assert!(h
        .effects
        .contains(&Effect::Volume(windoz_types::VolumeAction::Up)));
    assert!(h.notices.contains(&Notice::VolumeHud {
        level: 56,
        muted: false
    }));
    h.clear();
    h.ok("volume set 20 --no-gui");
    assert!(!h
        .notices
        .iter()
        .any(|n| matches!(n, Notice::VolumeHud { .. })));
}

#[test]
fn move_mouse_lazy_and_force() {
    let mut h = three_windows();
    h.q.mouse = windoz_types::Point { x: 5.0, y: 500.0 };
    let r = h.cli("move-mouse monitor-lazy-center");
    assert_eq!(r.stderr, "The mouse already belongs to the monitor. Tip: use --fail-if-noop to exit with non-zero code");
    assert_eq!(
        h.cli("move-mouse --fail-if-noop monitor-lazy-center")
            .exit_code,
        2
    );
    h.clear();
    h.ok("move-mouse monitor-force-center");
    assert!(h.effects.contains(&Effect::WarpMouse {
        position: laptop().frame.center()
    }));
    h.ok("focus --window-id 2");
    h.q.mouse = windoz_types::Point { x: 1.0, y: 970.0 };
    h.clear();
    h.ok("move-mouse window-lazy-center");
    assert!(h.effects.contains(&Effect::WarpMouse {
        position: h.frame(2).center()
    }));
}

#[test]
fn subscribe_events_and_initial_state() {
    let mut h = three_windows();
    let init = h.wm.subscribe_initial(&[
        SubscribeEvent::FocusChanged,
        SubscribeEvent::ModeChanged,
        SubscribeEvent::FocusedWorkspaceChanged,
    ]);
    assert_eq!(
        init[0],
        r#"{"_event":"focus-changed","windowId":1,"workspace":"1"}"#
    );
    assert_eq!(init[1], r#"{"_event":"mode-changed","mode":"main"}"#);
    assert_eq!(
        init[2],
        r#"{"_event":"focused-workspace-changed","prevWorkspace":"1","workspace":"1"}"#
    );
    h.clear();
    h.ok("workspace 2");
    assert_eq!(
        h.broadcasts(SubscribeEvent::FocusedWorkspaceChanged),
        vec![
            r#"{"_event":"focused-workspace-changed","prevWorkspace":"1","workspace":"2"}"#
                .to_string()
        ]
    );
    assert_eq!(
        h.broadcasts(SubscribeEvent::FocusChanged),
        vec![r#"{"_event":"focus-changed","workspace":"2"}"#.to_string()]
    );
    h.clear();
    h.open(win(9, 200, "new"));
    assert_eq!(h.broadcasts(SubscribeEvent::WindowDetected), vec![r#"{"_event":"window-detected","appBundleId":"com.google.Chrome","appName":"Google Chrome","windowId":9,"workspace":"2"}"#.to_string()]);
}

#[test]
fn callbacks_fire_with_env() {
    let cfg = format!(
        "on-focus-changed = ['exec-and-forget echo focus']\nexec-on-workspace-change = ['/bin/bash', '-c', 'echo ws']\non-mode-changed = ['exec-and-forget echo mode']\nafter-startup-command = ['exec-and-forget echo started']\n{SIMPLE_CONFIG}"
    );
    let mut h = Harness::with_config(&cfg);
    h.start(
        vec![laptop()],
        vec![app(100, "a", "A")],
        vec![win(1, 100, "a"), win(2, 100, "b")],
        Some(1),
    );
    let execs = h.execs();
    assert!(execs.iter().any(
        |(argv, _)| argv == &vec!["/bin/bash".to_string(), "-c".into(), "echo started".into()]
    ));
    h.clear();
    h.ok("focus --window-id 2");
    let execs = h.execs();
    let (argv, env) = execs
        .iter()
        .find(|(a, _)| a[2] == "echo focus")
        .expect("on-focus-changed ran");
    assert_eq!(argv[0], "/bin/bash");
    assert!(env.contains(&("AEROSPACE_WINDOW_ID".into(), "2".into())));
    assert!(env.contains(&("WINDOZ_WINDOW_ID".into(), "2".into())));
    h.clear();
    h.ok("workspace 3");
    let execs = h.execs();
    let (_, env) = execs
        .iter()
        .find(|(a, _)| a == &vec!["/bin/bash".to_string(), "-c".into(), "echo ws".into()])
        .expect("exec-on-workspace-change");
    assert!(env.contains(&("AEROSPACE_FOCUSED_WORKSPACE".into(), "3".into())));
    assert!(env.contains(&("AEROSPACE_PREV_WORKSPACE".into(), "1".into())));
    assert!(env.contains(&("WINDOZ_PREV_WORKSPACE".into(), "1".into())));
    assert!(env.contains(&("AEROSPACE_WORKSPACE".into(), "3".into())));
    h.clear();
    h.press("alt-shift-semicolon");
    assert!(h.execs().iter().any(|(a, _)| a[2] == "echo mode"));
}

#[test]
fn on_window_detected_rules() {
    let cfg = format!(
        r#"{SIMPLE_CONFIG}
[[on-window-detected]]
if.app-id = 'com.apple.finder'
run = ['layout floating']

[[on-window-detected]]
if.window-title-regex-substring = 'slack'
check-further-callbacks = true
run = 'move-node-to-workspace S'

[[on-window-detected]]
if.during-aerospace-startup = true
run = 'move-node-to-workspace 9'
"#
    );
    let mut h = Harness::with_config(&cfg);
    h.start(
        vec![laptop()],
        vec![app(1, "com.apple.finder", "Finder"), app(2, "x", "X")],
        vec![win(10, 2, "old")],
        Some(10),
    );
    assert_eq!(
        h.workspace_of(10).as_deref(),
        Some("9"),
        "during-startup rule"
    );
    h.open(win(11, 1, "Downloads"));
    assert_eq!(
        h.ok("list-windows --monitor all --pid 1 --format %{window-layout}"),
        "floating"
    );
    h.open(win(12, 2, "Slack | general"));
    assert_eq!(h.workspace_of(12).as_deref(), Some("S"));
    let r = h.cli("run-callback on-window-detected --window-id 10");
    assert_eq!(r.exit_code, 0);
}

#[test]
fn hot_plug_snapshot_resync_removes_dead_windows() {
    let mut h = three_windows();
    let windows: Vec<_> = h.windows.values().filter(|w| w.id != 3).cloned().collect();
    let apps: Vec<_> = h.apps.values().cloned().collect();
    h.event(PlatformEvent::Snapshot {
        monitors: vec![laptop()],
        apps,
        windows,
        focused_window: Some(1),
        focused_app: Some(100),
    });
    assert_eq!(h.dfs("1").len(), 2);
    let out = h.event(PlatformEvent::SystemDidWake);
    assert!(out.effects.contains(&Effect::Resync));
}

#[test]
fn shutdown_unhides() {
    let mut h = three_windows();
    h.ok("move-node-to-workspace --window-id 3 4");
    let out = h.wm.shutdown();
    assert!(out
        .effects
        .iter()
        .any(|e| matches!(e, Effect::SetFrame { id: 3, frame } if frame.x < 1500.0)));
}

#[test]
fn debug_windows_dump() {
    let mut h = three_windows();
    let out = h.ok("debug-windows");
    assert!(out.contains("window 1"), "{out}");
    assert!(out.contains("h_tiles"));
    let one = h.ok("debug-windows --window-id 2");
    assert!(one.contains("Google Chrome"));
    assert!(!h.wm.debug_dump().is_empty());
}

#[test]
fn parse_errors_and_help() {
    let mut h = three_windows();
    let r = h.cli("workspace --bogus 1");
    assert_eq!(r.exit_code, 2);
    assert!(!r.stderr.is_empty());
    let r = h.cli("workspace --help");
    assert_eq!(r.exit_code, 0);
    assert!(r.stdout.contains("workspace"));
}

#[test]
fn menu_bar_reload_and_enable() {
    let mut h = three_windows();
    let out = h.wm.set_enabled(false, &h.q);
    assert!(out.effects.contains(&Effect::RegisterHotkeys(vec![])));
    assert!(out
        .notices
        .iter()
        .any(|n| matches!(n, Notice::Status { enabled: false, .. })));
    write_config(
        &h.home,
        &SIMPLE_CONFIG.replace("alt-h = 'focus left'", "alt-y = 'focus left'"),
    );
    let (r, _) = h.wm.reload_config(true, &h.q);
    assert_eq!(r.exit_code, 0);
    let out = h.wm.set_enabled(true, &h.q);
    let regs = out.effects.iter().find_map(|e| {
        if let Effect::RegisterHotkeys(v) = e {
            Some(v.len())
        } else {
            None
        }
    });
    assert_eq!(regs, Some(5));
}

#[test]
fn startup_config_errors_fall_back_to_defaults() {
    let mut h = Harness::with_config("bogus = 1\n");
    assert!(h
        .notices
        .iter()
        .any(|n| matches!(n, Notice::ConfigErrors { .. })));
    // Built-in default bindings are active.
    assert!(h.is_registered("alt-shift-semicolon"));
    h.start(
        vec![laptop()],
        vec![app(1, "a", "A")],
        vec![win(1, 1, "a")],
        Some(1),
    );
    assert_eq!(h.ok("list-windows --all --count"), "1");
}

#[test]
fn window_that_refuses_to_close_stays_managed() {
    let mut h = three_windows();
    h.simulate_close = false;
    h.ok("close --window-id 2");
    assert_eq!(h.ok("list-windows --all --count"), "3");
    assert_eq!(h.dfs("1").len(), 3);
}

#[test]
fn closing_the_focused_window_focuses_the_next_one_natively() {
    let mut h = three_windows();
    h.ok("focus --window-id 2");
    h.clear();
    h.close(2);
    let f = h
        .focused_win()
        .expect("focus moved to another window of the workspace");
    assert_ne!(f, 2);
    assert!(h.effects.contains(&Effect::FocusWindow { id: f }));
}

#[test]
fn top_level_help_flags_print_the_command_list() {
    let mut h = Harness::with_config(USER_CONFIG);
    h.start(vec![laptop()], vec![], vec![], None);
    for flag in ["--help", "-h"] {
        let out = h.cli(flag);
        assert_eq!(out.exit_code, 0, "{flag}");
        assert!(
            out.stdout.starts_with("USAGE: windoz"),
            "{flag}: {:?}",
            out.stdout
        );
        assert!(out.stdout.contains("layout-preset"), "{flag}");
    }
    assert!(h
        .cli("workspace --help")
        .stdout
        .starts_with("USAGE: workspace"));
}
