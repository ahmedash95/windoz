//! Phase 6 built-ins: layout presets, ghost windows, workspace memory, monitor setups and app
//! workspace memory.

mod common;

use common::*;
use windoz_core::Notice;
use windoz_types::{PlatformEvent, Rect};

fn center_of(m: &windoz_types::MonitorInfo) -> Rect {
    let c = m.visible_frame.center();
    Rect::new(c.x - 300.0, c.y - 200.0, 600.0, 400.0)
}

fn apps() -> Vec<windoz_types::AppInfo> {
    vec![
        app(100, "com.mitchellh.ghostty", "Ghostty"),
        app(200, "com.google.Chrome", "Google Chrome"),
        app(300, "com.tinyspeck.slackmacgap", "Slack"),
    ]
}

fn user(persisted: Option<String>) -> Harness {
    let mut h = Harness::with_config_and_state(USER_CONFIG, persisted);
    h.start(
        vec![laptop()],
        apps(),
        vec![
            win(1, 100, "term"),
            win(2, 200, "chrome"),
            win(3, 100, "term 2"),
        ],
        Some(1),
    );
    h
}

fn root_layout(h: &mut Harness) -> String {
    h.ok("list-workspaces --focused --format %{workspace-root-container-layout}")
}

// ----- layout presets -----

#[test]
fn preset_cycle_goes_fullscreen_column_rows_custom() {
    let mut h = user(None);
    h.press("alt-ctrl-left");
    assert_eq!(root_layout(&mut h), "h_accordion");
    let f = h.frame(1);
    assert_eq!(h.frame(2), f, "fullscreen: every window fills the screen");
    h.press("alt-ctrl-left");
    assert_eq!(root_layout(&mut h), "h_tiles");
    h.press("alt-ctrl-left");
    assert_eq!(root_layout(&mut h), "v_tiles");
    h.press("alt-ctrl-left");
    assert_eq!(root_layout(&mut h), "h_master_stack");
    h.press("alt-ctrl-left");
    assert_eq!(root_layout(&mut h), "h_accordion", "wraps around");
}

#[test]
fn custom_preset_puts_the_focused_window_on_the_left_at_60_percent() {
    let mut h = user(None);
    h.ok("focus --window-id 3");
    h.press("alt-ctrl-m");
    assert_eq!(h.dfs("1")[0], 3);
    let main = h.frame(3);
    assert_eq!(main.x, 10.0);
    assert!(main.width > 885.0 && main.width < 895.0, "{main:?}");
    for id in [1, 2] {
        assert!(
            h.frame(id).x > main.max_x(),
            "stack on the right: {:?}",
            h.frame(id)
        );
    }
}

#[test]
fn custom_preset_keeps_main_size_when_alone() {
    let mut h = Harness::with_config(USER_CONFIG);
    h.start(vec![laptop()], apps(), vec![win(1, 100, "term")], Some(1));
    h.press("alt-ctrl-m");
    let f = h.frame(1);
    assert_eq!(f.x, 10.0);
    assert!(f.width > 885.0 && f.width < 895.0, "{f:?}");
    // A second window joins the stack; the main one doesn't jump.
    h.open(win(2, 200, "chrome"));
    assert_eq!(h.frame(1), f);
    assert!(h.frame(2).x > f.max_x());
}

#[test]
fn preset_is_reapplied_when_a_window_opens() {
    let mut h = user(None);
    h.press("alt-ctrl-c"); // column
    h.ok("focus --window-id 1");
    h.ok("move up"); // tree change that doesn't forget the preset
    assert_eq!(root_layout(&mut h), "v_tiles");
    h.open(win(4, 200, "chrome 2"));
    assert_eq!(root_layout(&mut h), "h_tiles");
    assert_eq!(h.dfs("1").len(), 4);
    let widths: Vec<f64> = h.dfs("1").iter().map(|id| h.frame(*id).width).collect();
    let max = widths.iter().cloned().fold(0.0, f64::max);
    let min = widths.iter().cloned().fold(f64::MAX, f64::min);
    assert!(max - min <= 6.0, "balanced: {widths:?}");
}

#[test]
fn manual_layout_keys_forget_the_preset() {
    let mut h = user(None);
    h.press("alt-ctrl-r"); // rows
    assert_eq!(root_layout(&mut h), "v_tiles");
    h.press("alt-slash"); // layout tiles horizontal vertical → h_tiles, forgets
    assert_eq!(root_layout(&mut h), "h_tiles");
    h.open(win(4, 200, "chrome 2"));
    assert_eq!(
        root_layout(&mut h),
        "h_tiles",
        "rows not re-applied after a manual layout"
    );
    // Service-mode join-with and flatten forget too.
    h.press("alt-ctrl-f");
    h.press("alt-shift-semicolon");
    h.press("r");
    assert_eq!(h.wm.mode().as_deref(), Some("main"));
    h.open(win(5, 200, "chrome 3"));
    assert_eq!(
        root_layout(&mut h),
        "h_accordion",
        "flatten keeps the root layout but…"
    );
    h.press("alt-ctrl-c");
    h.ok("layout-preset --forget");
    h.ok("layout v_tiles");
    h.open(win(6, 200, "chrome 4"));
    assert_eq!(root_layout(&mut h), "v_tiles");
}

#[test]
fn layout_preset_command_errors_and_workspace_flag() {
    let mut h = user(None);
    let r = h.cli("layout-preset nope");
    assert_eq!(r.exit_code, 2);
    assert!(
        r.stderr.contains("Unknown layout preset 'nope'"),
        "{}",
        r.stderr
    );
    h.ok("move-node-to-workspace --window-id 2 4");
    h.ok("layout-preset --workspace 4 rows");
    assert_eq!(h.ok("list-workspaces --monitor all --format '%{workspace}:%{workspace-root-container-layout}' --empty no"), "1:h_tiles\n4:v_tiles");
}

#[test]
fn presets_are_remembered_per_monitor_setup_with_global_fallback() {
    let mut h = user(None);
    h.press("alt-ctrl-r"); // laptop setup: rows
                           // Office: plug the external. Never picked anything there → falls back to rows.
    h.monitors = vec![laptop(), external()];
    h.event(PlatformEvent::MonitorsChanged(vec![laptop(), external()]));
    assert_eq!(root_layout(&mut h), "v_tiles");
    h.press("alt-ctrl-f"); // office: fullscreen
    assert_eq!(root_layout(&mut h), "h_accordion");
    h.monitors = vec![laptop()];
    h.event(PlatformEvent::MonitorsChanged(vec![laptop()]));
    // Back on the laptop: the global "last picked" is fullscreen now, but the laptop setup
    // remembers rows.
    assert_eq!(root_layout(&mut h), "v_tiles");
}

// ----- ghost windows -----

#[test]
fn offscreen_windows_become_ghosts_and_come_back_in_place() {
    let mut h = user(None);
    let order = h.dfs("1");
    let middle = order[1];
    let visible: Vec<u32> = order.iter().copied().filter(|w| *w != middle).collect();
    h.event(PlatformEvent::OnScreenChanged {
        on_screen: visible.clone(),
    });
    assert_eq!(h.dfs("1"), visible, "ghost left the tree");
    assert_eq!(
        h.ok(&format!(
            "list-windows --workspace 1 --pid {} --format '%{{window-id}} %{{window-layout}}'",
            h.windows[&middle].pid
        ))
        .lines()
        .filter(|l| l.ends_with("ghost"))
        .count(),
        1
    );
    // The remaining windows share the screen.
    let w = h.frame(visible[0]).width;
    assert!(w > 700.0, "{w}");
    h.event(PlatformEvent::OnScreenChanged {
        on_screen: order.clone(),
    });
    assert_eq!(h.dfs("1"), order, "back at the same position");
}

#[test]
fn ghosts_are_not_moved_to_the_corner() {
    let mut h = user(None);
    h.event(PlatformEvent::OnScreenChanged {
        on_screen: vec![1, 2],
    });
    let ghost_frame = h.frame(3);
    h.ok("workspace 2");
    assert_eq!(h.frame(3), ghost_frame);
    assert!(h.is_hidden(1));
}

#[test]
fn focusing_a_ghost_brings_it_back() {
    let mut h = user(None);
    h.event(PlatformEvent::OnScreenChanged {
        on_screen: vec![1, 2],
    });
    assert_eq!(h.dfs("1").len(), 2);
    h.focus_native(3);
    assert_eq!(h.dfs("1").len(), 3);
    assert_eq!(h.focused_win(), Some(3));
}

#[test]
fn windows_offscreen_on_hidden_workspaces_are_left_alone() {
    let mut h = user(None);
    h.ok("move-node-to-workspace --window-id 2 5");
    h.ok("move-node-to-workspace --window-id 3 5");
    h.event(PlatformEvent::OnScreenChanged { on_screen: vec![1] });
    assert_eq!(h.dfs("5").len(), 2, "invisible workspace: stays tiled");
    h.ok("workspace 5");
    // Just un-hidden from the corner: their flags are stale until the platform reports again.
    assert_eq!(h.dfs("5").len(), 2);
    let focused = h.focused_win().unwrap();
    h.event(PlatformEvent::OnScreenChanged { on_screen: vec![] });
    // The natively focused window is never treated as a ghost.
    assert_eq!(h.dfs("5"), vec![focused]);
}

#[test]
fn new_offscreen_window_starts_as_ghost() {
    let mut h = user(None);
    h.open(windoz_types::WindowInfo {
        is_on_screen: false,
        ..win(4, 200, "background tab")
    });
    assert_eq!(h.dfs("1").len(), 3);
    assert_eq!(h.workspace_of(4).as_deref(), Some("1"));
}

// ----- workspace memory -----

fn persisted_after(f: impl FnOnce(&mut Harness)) -> String {
    let mut h = user(None);
    f(&mut h);
    h.persisted.clone().expect("state persisted")
}

#[test]
fn state_is_persisted_on_change_only() {
    let mut h = user(None);
    let n = h
        .notices
        .iter()
        .filter(|n| matches!(n, Notice::PersistState(_)))
        .count();
    assert!(n >= 1);
    h.clear();
    h.ok("list-windows --all");
    assert!(
        !h.notices
            .iter()
            .any(|n| matches!(n, Notice::PersistState(_))),
        "no change, no write"
    );
    h.ok("move-node-to-workspace --window-id 2 4");
    assert!(h
        .notices
        .iter()
        .any(|n| matches!(n, Notice::PersistState(_))));
}

#[test]
fn restart_restores_workspaces_and_window_order() {
    let state = persisted_after(|h| {
        h.ok("focus --window-id 3");
        h.ok("move left");
        h.ok("move left"); // order is now 3, 1, 2 (or similar non-default)
        h.ok("move-node-to-workspace --window-id 2 4");
        h.ok("layout-preset --workspace 4 rows");
    });
    let mut h1 = user(Some(state.clone()));
    let order = h1.dfs("1");
    assert_eq!(order, vec![3, 1], "order restored, not discovery order");
    assert_eq!(h1.workspace_of(2).as_deref(), Some("4"));
    assert_eq!(h1.ok("list-workspaces --monitor all --empty no --format '%{workspace}:%{workspace-root-container-layout}'"), "1:h_tiles\n4:v_tiles");
    assert!(
        h1.placement_logs()
            .iter()
            .any(|l| l.contains("(2): 1 -> 4")),
        "{:?}",
        h1.placement_logs()
    );
}

#[test]
fn reboot_restores_by_app_and_title_then_app() {
    let state = persisted_after(|h| {
        h.ok("move-node-to-workspace --window-id 2 4");
        h.ok("move-node-to-workspace --window-id 3 7");
    });
    // New window ids after a reboot; same titles for chrome, a new title for a terminal.
    let mut h = Harness::with_config_and_state(USER_CONFIG, Some(state));
    h.start(
        vec![laptop()],
        apps(),
        vec![
            win(11, 100, "term"),
            win(12, 200, "chrome"),
            win(13, 100, "term 2"),
            win(14, 200, "new chrome"),
        ],
        Some(11),
    );
    assert_eq!(h.workspace_of(12).as_deref(), Some("4"), "app + title");
    assert_eq!(h.workspace_of(13).as_deref(), Some("7"), "app + title");
    assert_eq!(h.workspace_of(11).as_deref(), Some("1"));
    // Unknown title: the app's first remembered workspace.
    assert_eq!(h.workspace_of(14).as_deref(), Some("4"), "app fallback");
}

#[test]
fn closed_apps_are_remembered_for_their_next_launch() {
    let state = persisted_after(|h| {
        h.open(win(5, 300, "Slack | general"));
        h.ok("move-node-to-workspace --window-id 5 S");
        h.close(5);
        h.event(PlatformEvent::AppTerminated { pid: 300 });
    });
    assert!(state.contains("com.tinyspeck.slackmacgap"), "{state}");
    let mut h = user(Some(state));
    h.launch(app(301, "com.tinyspeck.slackmacgap", "Slack"));
    h.open(win(50, 301, "Slack | random"));
    assert_eq!(h.workspace_of(50).as_deref(), Some("S"));
    assert_eq!(
        h.focused_ws(),
        "1",
        "focus doesn't follow: Ghostty was focused"
    );
    assert!(
        h.placement_logs()
            .iter()
            .any(|l| l == "new window com.tinyspeck.slackmacgap (50): 1 -> S"),
        "{:?}",
        h.placement_logs()
    );
}

// ----- app workspace memory -----

#[test]
fn new_window_joins_its_apps_workspace_without_flash() {
    let mut h = user(None);
    h.ok("move-node-to-workspace --window-id 2 3");
    h.clear();
    let out = h.open(win(4, 200, "chrome 2"));
    assert_eq!(h.workspace_of(4).as_deref(), Some("3"));
    // No frame on the current workspace's screen area first: it goes straight to the corner.
    for e in &out.effects {
        if let windoz_types::Effect::SetFrame { id: 4, frame } = e {
            assert!(
                !laptop().visible_frame.contains(frame.center()),
                "flash at {frame:?}"
            );
        }
    }
    assert_eq!(h.focused_ws(), "1");
}

#[test]
fn focus_follows_when_you_were_using_that_app() {
    let mut h = user(None);
    h.ok("move-node-to-workspace --window-id 1 3");
    h.ok("focus --window-id 3"); // Ghostty, on workspace 1
    h.ok("move-node-to-workspace --window-id 3 3");
    h.ok("workspace 1");
    h.ok("focus --window-id 2");
    h.event(PlatformEvent::AppActivated { pid: 100 });
    h.open(win(4, 100, "term 3"));
    assert_eq!(h.workspace_of(4).as_deref(), Some("3"));
    assert_eq!(h.focused_ws(), "3");
    assert_eq!(h.focused_win(), Some(4));
}

#[test]
fn app_memory_stays_put_cases() {
    let mut h = user(None);
    // The app already has a window here.
    h.open(win(4, 100, "term 3"));
    assert_eq!(h.workspace_of(4).as_deref(), Some("1"));
    // Spread over several workspaces (and none here).
    h.ok("move-node-to-workspace --window-id 1 5");
    h.ok("move-node-to-workspace --window-id 3 6");
    h.ok("move-node-to-workspace --window-id 4 6");
    h.open(win(7, 100, "term 4"));
    assert_eq!(
        h.workspace_of(7).as_deref(),
        Some("1"),
        "spread out: stays put"
    );
    // Dialogs stay where macOS put them.
    h.ok("move-node-to-workspace --window-id 2 8");
    h.open(dialog(9, 200, "Print"));
    assert_eq!(h.workspace_of(9).as_deref(), Some("1"));
}

#[test]
fn roaming_apps_stay_where_they_open() {
    let cfg = USER_CONFIG.replace("roaming-apps = []", "roaming-apps = ['com.google.Chrome']");
    let mut h = Harness::with_config(&cfg);
    h.start(
        vec![laptop()],
        apps(),
        vec![win(1, 100, "term"), win(2, 200, "chrome")],
        Some(1),
    );
    h.ok("move-node-to-workspace --window-id 2 3");
    h.open(win(4, 200, "chrome 2"));
    assert_eq!(h.workspace_of(4).as_deref(), Some("1"));
}

#[test]
fn user_rules_run_first_and_win() {
    let cfg = format!(
        "{USER_CONFIG}\n[[on-window-detected]]\nif.app-id = 'com.google.Chrome'\nrun = 'move-node-to-workspace W'\n"
    );
    let mut h = Harness::with_config(&cfg);
    h.start(
        vec![laptop()],
        apps(),
        vec![win(1, 100, "term"), win(2, 200, "chrome")],
        Some(1),
    );
    h.ok("move-node-to-workspace --window-id 2 3");
    h.open(win(4, 200, "chrome 2"));
    assert_eq!(h.workspace_of(4).as_deref(), Some("W"));
}

// ----- monitor setups -----

#[test]
fn monitor_setup_arrangement_is_restored() {
    // Office: show C on the external and keep that in mind.
    let mut h = Harness::with_config(USER_CONFIG);
    h.start(
        vec![laptop(), external()],
        apps(),
        vec![
            win_at(1, 100, "term", center_of(&laptop())),
            win_at(2, 200, "chrome", center_of(&external())),
        ],
        Some(1),
    );
    assert!(h
        .placement_logs()
        .iter()
        .any(|l| l.ends_with("first time seen, remembering it from now on")));
    h.ok("workspace C");
    h.ok("move-node-to-workspace --window-id 2 C");
    h.ok("workspace 2");
    let state = h.persisted.clone().unwrap();
    // Restart in the office: visible workspaces come back.
    let mut h2 = Harness::with_config_and_state(USER_CONFIG, Some(state));
    h2.start(
        vec![laptop(), external()],
        apps(),
        vec![
            win_at(1, 100, "term", center_of(&laptop())),
            win_at(2, 200, "chrome", center_of(&external())),
        ],
        Some(1),
    );
    assert_eq!(h2.wm.visible_workspaces()[1], "C");
    assert!(
        h2.placement_logs()
            .iter()
            .any(|l| l.contains("workspace moves")),
        "{:?}",
        h2.placement_logs()
    );
}

#[test]
fn hot_plug_applies_the_remembered_setup() {
    let mut h = Harness::with_config(USER_CONFIG);
    h.start(
        vec![laptop(), external()],
        apps(),
        vec![
            win_at(1, 100, "term", center_of(&laptop())),
            win_at(2, 200, "chrome", center_of(&external())),
        ],
        Some(1),
    );
    h.ok("workspace D");
    h.ok("workspace 1");
    h.monitors = vec![laptop()];
    h.event(PlatformEvent::MonitorsChanged(vec![laptop()]));
    assert_eq!(h.wm.visible_workspaces(), vec!["1".to_string()]);
    h.monitors = vec![laptop(), external()];
    h.event(PlatformEvent::MonitorsChanged(vec![laptop(), external()]));
    assert_eq!(
        h.wm.visible_workspaces(),
        vec!["1".to_string(), "D".to_string()]
    );
}

/// Regression: a config with none of the windoz-only keys (the AeroSpace default config, which
/// "Open config" writes on first use) must still remember workspaces across restarts.
#[test]
fn restart_restores_workspaces_with_the_plain_default_config() {
    fn start(persisted: Option<String>) -> Harness {
        let mut h = Harness::with_config_and_state(windoz_config::DEFAULT_CONFIG_TOML, persisted);
        h.start(
            vec![laptop()],
            apps(),
            vec![
                win(1, 100, "term"),
                win(2, 200, "chrome"),
                win(3, 100, "term 2"),
            ],
            Some(1),
        );
        h
    }
    let mut h = start(None);
    h.ok("move-node-to-workspace --window-id 2 4");
    h.ok("move-node-to-workspace --window-id 3 B");
    let state = h
        .persisted
        .clone()
        .expect("state persisted with the default config");

    let h1 = start(Some(state));
    assert_eq!(h1.workspace_of(1).as_deref(), Some("1"));
    assert_eq!(h1.workspace_of(2).as_deref(), Some("4"));
    assert_eq!(h1.workspace_of(3).as_deref(), Some("B"));
}

// ----- window placement per monitor setup -----

fn office() -> Harness {
    let mut h = Harness::with_config(USER_CONFIG);
    h.start(
        vec![laptop(), external()],
        apps(),
        vec![
            win_at(1, 100, "term", center_of(&laptop())),
            win_at(2, 200, "chrome", center_of(&laptop())),
            win_at(3, 100, "term 2", center_of(&laptop())),
        ],
        Some(1),
    );
    h
}

fn plug(h: &mut Harness, monitors: Vec<windoz_types::MonitorInfo>) {
    h.monitors = monitors.clone();
    h.event(PlatformEvent::MonitorsChanged(monitors));
}

#[test]
fn windows_go_back_to_their_workspace_in_each_setup() {
    let mut h = office();
    h.ok("move-node-to-workspace --window-id 2 C");
    // Laptop only: chrome lives on 3 there.
    plug(&mut h, vec![laptop()]);
    assert_eq!(h.workspace_of(2).as_deref(), Some("C"), "first time: nothing moves");
    h.ok("move-node-to-workspace --window-id 2 3");
    plug(&mut h, vec![laptop(), external()]);
    assert_eq!(h.workspace_of(2).as_deref(), Some("C"), "office placement");
    assert!(
        h.placement_logs()
            .iter()
            .any(|l| l == "com.google.Chrome (2): 3 -> C"),
        "{:?}",
        h.placement_logs()
    );
    plug(&mut h, vec![laptop()]);
    assert_eq!(h.workspace_of(2).as_deref(), Some("3"), "laptop placement");
    assert_eq!(h.workspace_of(1).as_deref(), Some("1"), "untouched");
}

#[test]
fn windows_opened_since_stay_put_on_a_setup_switch() {
    let mut h = office();
    plug(&mut h, vec![laptop()]);
    h.open(win(9, 100, "term 3"));
    h.ok("move-node-to-workspace --window-id 9 5");
    plug(&mut h, vec![laptop(), external()]);
    assert_eq!(
        h.workspace_of(9).as_deref(),
        Some("5"),
        "the office setup never saw this window, so it doesn't join Ghostty's office workspace"
    );
}

#[test]
fn window_order_comes_back_with_the_setup() {
    let mut h = office();
    h.ok("move-node-to-workspace --window-id 2 C");
    h.ok("move-node-to-workspace --window-id 3 C");
    h.ok("focus --window-id 3");
    h.ok("move left");
    assert_eq!(h.dfs("C"), vec![3, 2]);
    plug(&mut h, vec![laptop()]);
    h.ok("move-node-to-workspace --window-id 2 4");
    h.ok("move-node-to-workspace --window-id 3 4");
    assert_eq!(h.dfs("4"), vec![2, 3]);
    plug(&mut h, vec![laptop(), external()]);
    assert_eq!(h.dfs("C"), vec![3, 2], "office order, not move order");
}

#[test]
fn starting_in_another_setup_uses_that_setups_placement() {
    let mut h = office();
    h.ok("move-node-to-workspace --window-id 2 C");
    plug(&mut h, vec![laptop()]);
    h.ok("move-node-to-workspace --window-id 2 3");
    let state = h.persisted.clone().unwrap();
    // Restart (or reboot) while docked in the office again.
    let mut h2 = Harness::with_config_and_state(USER_CONFIG, Some(state.clone()));
    h2.start(
        vec![laptop(), external()],
        apps(),
        vec![
            win_at(1, 100, "term", center_of(&laptop())),
            win_at(2, 200, "chrome", center_of(&laptop())),
        ],
        Some(1),
    );
    assert_eq!(h2.workspace_of(2).as_deref(), Some("C"));
    // Restart on the laptop: the last placement, no setup moves.
    let mut h3 = Harness::with_config_and_state(USER_CONFIG, Some(state));
    h3.start(
        vec![laptop()],
        apps(),
        vec![win(1, 100, "term"), win(2, 200, "chrome")],
        Some(1),
    );
    assert_eq!(h3.workspace_of(2).as_deref(), Some("3"));
}

#[test]
fn new_windows_follow_the_apps_workspace_in_this_setup() {
    let mut h = office();
    h.open(win(5, 300, "Slack | general"));
    h.ok("move-node-to-workspace --window-id 5 A");
    h.close(5);
    h.event(PlatformEvent::AppTerminated { pid: 300 });
    plug(&mut h, vec![laptop()]);
    h.launch(app(301, "com.tinyspeck.slackmacgap", "Slack"));
    h.open(win(6, 301, "Slack | general"));
    h.ok("move-node-to-workspace --window-id 6 S");
    h.close(6);
    h.event(PlatformEvent::AppTerminated { pid: 301 });

    plug(&mut h, vec![laptop(), external()]);
    h.launch(app(302, "com.tinyspeck.slackmacgap", "Slack"));
    h.open(win(7, 302, "Slack | random"));
    assert_eq!(h.workspace_of(7).as_deref(), Some("A"), "office");
    h.close(7);
    h.event(PlatformEvent::AppTerminated { pid: 302 });

    plug(&mut h, vec![laptop()]);
    h.launch(app(303, "com.tinyspeck.slackmacgap", "Slack"));
    h.open(win(8, 303, "Slack | random"));
    assert_eq!(h.workspace_of(8).as_deref(), Some("S"), "laptop");
}
