//! Two monitors: force assignment, monitor commands, boundaries, hot-plug, per-monitor gaps.

mod common;

use common::*;
use windoz_command::SubscribeEvent;
use windoz_types::{Effect, PlatformEvent, Point, Rect};

fn center_of(m: &windoz_types::MonitorInfo) -> Rect {
    let c = m.visible_frame.center();
    Rect::new(c.x - 300.0, c.y - 200.0, 600.0, 400.0)
}

fn two_monitors() -> Harness {
    let mut h = Harness::with_config(USER_CONFIG);
    h.start(
        vec![laptop(), external()],
        vec![
            app(100, "com.mitchellh.ghostty", "Ghostty"),
            app(200, "com.google.Chrome", "Google Chrome"),
        ],
        vec![
            win_at(1, 100, "term", center_of(&laptop())),
            win_at(2, 200, "chrome", center_of(&external())),
            win_at(3, 100, "term 2", center_of(&laptop())),
        ],
        Some(1),
    );
    h
}

#[test]
fn startup_puts_windows_on_their_monitors_workspace() {
    let mut h = two_monitors();
    assert_eq!(
        h.wm.visible_workspaces(),
        vec!["1".to_string(), "A".to_string()]
    );
    assert_eq!(h.workspace_of(1).as_deref(), Some("1"));
    assert_eq!(h.workspace_of(2).as_deref(), Some("A"));
    assert_eq!(h.focused_ws(), "1");
    let ext = external().visible_frame;
    assert!(inside(&h.frame(2), &ext), "{:?}", h.frame(2));
    assert_eq!(
        h.ok("list-monitors"),
        "1 | Built-in Retina Display\n2 | DELL U2720Q"
    );
    assert_eq!(h.ok("list-workspaces --monitor 2 --visible"), "A");
    assert_eq!(h.ok("list-workspaces --monitor 1 --empty no"), "1");
}

#[test]
fn letters_live_on_the_secondary_and_numbers_on_main() {
    let mut h = two_monitors();
    let mon = h.ok("list-workspaces --monitor 2 --format %{workspace}");
    assert!(
        mon.lines()
            .all(|w| w.chars().all(|c| c.is_ascii_uppercase())),
        "{mon}"
    );
    assert!(mon.contains('Z'));
    let main = h.ok("list-workspaces --monitor 1");
    assert_eq!(main.lines().next(), Some("1"));
    assert!(!main.contains('A'));
}

#[test]
fn switching_to_a_letter_focuses_the_external_and_moves_the_mouse() {
    let mut h = two_monitors();
    h.clear();
    h.ok("workspace B");
    assert_eq!(
        h.wm.visible_workspaces(),
        vec!["1".to_string(), "B".to_string()]
    );
    assert!(h.is_hidden(2), "A is hidden now");
    assert!(!h.is_hidden(1), "1 stays visible on the laptop");
    // on-focused-monitor-changed = ['move-mouse monitor-lazy-center']
    assert!(
        h.effects.contains(&Effect::WarpMouse {
            position: external().frame.center()
        }),
        "{:?}",
        h.effects
    );
    assert_eq!(
        h.broadcasts(SubscribeEvent::FocusedMonitorChanged),
        vec![r#"{"_event":"focused-monitor-changed","monitorId":2,"workspace":"B"}"#.to_string()]
    );
}

#[test]
fn hidden_windows_go_to_their_monitors_corner() {
    let mut h = two_monitors();
    h.ok("workspace B");
    let f = h.frame(2);
    let ext = external().visible_frame;
    assert!(
        f.x >= ext.max_x() - 1.5 || f.max_x() <= ext.x + 1.5,
        "{f:?}"
    );
}

#[test]
fn workspace_next_cycles_the_focused_monitor_only() {
    let mut h = two_monitors();
    h.ok("workspace A");
    h.ok("workspace --wrap-around prev");
    assert_eq!(h.focused_ws(), "Z");
    h.ok("workspace --wrap-around next");
    assert_eq!(h.focused_ws(), "A");
    h.ok("workspace 9");
    h.ok("workspace --wrap-around next");
    assert_eq!(
        h.focused_ws(),
        "1",
        "1-9 on the laptop, wraps (10 doesn't exist)"
    );
}

#[test]
fn move_workspace_to_monitor_refuses_forced_workspaces() {
    let mut h = two_monitors();
    let r = h.cli("move-workspace-to-monitor --wrap-around next");
    assert_eq!(r.exit_code, 2);
    assert_eq!(
        r.stderr,
        "Can't move workspace '1' to monitor 'DELL U2720Q'. workspace-to-monitor-force-assignment doesn't allow it"
    );
    // An unassigned workspace moves and stays focused.
    h.ok("workspace H");
    h.ok("move-node-to-workspace --window-id 3 H");
    h.ok("move-workspace-to-monitor --wrap-around next");
    assert_eq!(h.focused_ws(), "H");
    assert_eq!(
        h.wm.visible_workspaces(),
        vec!["1".to_string(), "H".to_string()]
    );
    assert!(inside(&h.frame(3), &external().visible_frame));
}

#[test]
fn summon_workspace() {
    let mut h = two_monitors();
    let r = h.cli("summon-workspace B");
    assert_eq!(r.exit_code, 2);
    assert!(r
        .stderr
        .contains("workspace-to-monitor-force-assignment doesn't allow it"));
    h.ok("workspace H");
    h.ok("workspace A");
    h.ok("summon-workspace H");
    assert_eq!(
        h.wm.visible_workspaces(),
        vec!["1".to_string(), "H".to_string()]
    );
    let r = h.cli("summon-workspace H");
    assert_eq!(r.stderr, "Workspace 'H' is already visible on the focused monitor. Tip: use --fail-if-noop to exit with non-zero code");
}

#[test]
fn focus_monitor_and_move_node_to_monitor() {
    let mut h = two_monitors();
    h.ok("focus-monitor right");
    assert_eq!(h.focused_ws(), "A");
    assert_eq!(
        h.cli("focus-monitor right").stderr,
        "No monitors in direction right"
    );
    h.ok("focus-monitor --wrap-around next");
    assert_eq!(h.focused_ws(), "1");
    h.ok("focus --window-id 3");
    h.ok("move-node-to-monitor right");
    assert_eq!(h.workspace_of(3).as_deref(), Some("A"));
    assert_eq!(h.focused_ws(), "1");
    h.ok("move-node-to-monitor --focus-follows-window --window-id 1 2");
    assert_eq!(h.focused_ws(), "A");
    assert_eq!(h.focused_win(), Some(1));
}

#[test]
fn focus_crosses_monitors_with_all_monitors_outer_frame() {
    let mut h = two_monitors();
    let order = h.dfs("1");
    h.ok(&format!("focus --window-id {}", order[order.len() - 1]));
    h.ok("focus right");
    assert_eq!(h.focused_ws(), "1", "workspace boundaries by default");
    h.ok("focus --boundaries all-monitors-outer-frame right");
    assert_eq!(h.focused_ws(), "A");
    assert_eq!(h.focused_win(), Some(2));
    h.ok("focus --boundaries all-monitors-outer-frame --boundaries-action wrap-around-all-monitors right");
    assert_eq!(h.focused_ws(), "1");
}

#[test]
fn move_crosses_to_the_next_monitor() {
    let mut h = two_monitors();
    let order = h.dfs("1");
    let last = order[order.len() - 1];
    h.ok(&format!("focus --window-id {last}"));
    h.ok("move --boundaries all-monitors-outer-frame right");
    assert_eq!(h.workspace_of(last).as_deref(), Some("A"));
    assert_eq!(
        h.focused_win(),
        Some(last),
        "focus follows the moved window"
    );
    // At the outer edge there is no monitor: default action creates an implicit container.
    h.ok("move --boundaries all-monitors-outer-frame --boundaries-action fail right");
    let r = h.cli("move --boundaries all-monitors-outer-frame --boundaries-action fail right");
    assert_eq!(r.exit_code, 2);
}

#[test]
fn unplugging_and_replugging_the_external() {
    let mut h = two_monitors();
    h.ok("workspace B");
    h.ok("move-node-to-workspace --window-id 3 B");
    h.monitors = vec![laptop()];
    h.event(PlatformEvent::MonitorsChanged(vec![laptop()]));
    // The focused workspace stays visible.
    assert_eq!(h.wm.visible_workspaces(), vec!["B".to_string()]);
    assert!(!h.is_hidden(3));
    // Everything lives on the laptop now; letters resolve to 'main' through ['secondary', 'main'].
    assert_eq!(h.wm.visible_workspaces().len(), 1);
    let all = h.ok("list-workspaces --monitor 1");
    assert!(all.contains('A') && all.contains('B'), "{all}");
    for id in [1, 2, 3] {
        let f = h.frame(id);
        assert!(
            f.max_x() <= laptop().frame.max_x() + 1.0 || h.is_hidden(id),
            "window {id} at {f:?}"
        );
    }
    h.monitors = vec![laptop(), external()];
    h.event(PlatformEvent::MonitorsChanged(vec![laptop(), external()]));
    assert_eq!(h.wm.visible_workspaces().len(), 2);
    let ext_ws = h.wm.visible_workspaces()[1].clone();
    assert!(ext_ws.chars().all(|c| c.is_ascii_uppercase()), "{ext_ws}");
}

#[test]
fn per_monitor_gaps() {
    let cfg = SIMPLE_CONFIG.replace(
        "gaps.outer.top = 10",
        "gaps.outer.top = [{ monitor.main = 16 }, { monitor.'dell' = 32 }, 24]",
    );
    let mut h = Harness::with_config(&cfg);
    h.start(
        vec![laptop(), external()],
        vec![app(1, "a", "A")],
        vec![
            win_at(1, 1, "a", center_of(&laptop())),
            win_at(2, 1, "b", center_of(&external())),
        ],
        Some(1),
    );
    assert_eq!(h.frame(1).y, laptop().visible_frame.y + 16.0);
    assert_eq!(h.frame(2).y, external().visible_frame.y + 32.0);
}

#[test]
fn floating_window_follows_its_workspace_to_another_monitor() {
    let mut h = two_monitors();
    h.ok("workspace H");
    h.open(dialog(9, 100, "prefs"));
    assert_eq!(h.workspace_of(9).as_deref(), Some("H"));
    h.ok("move-workspace-to-monitor right");
    let f = h.frame(9);
    assert!(external().frame.contains(f.center()), "{f:?}");
}

#[test]
fn list_monitors_mouse_filter() {
    let mut h = two_monitors();
    h.q.mouse = Point {
        x: 2000.0,
        y: 500.0,
    };
    assert_eq!(
        h.ok("list-monitors --mouse --format %{monitor-name}"),
        "DELL U2720Q"
    );
    assert_eq!(
        h.ok("list-monitors --focused no --format %{monitor-id}"),
        "2"
    );
    assert_eq!(h.ok("list-workspaces --monitor mouse --visible"), "A");
}
