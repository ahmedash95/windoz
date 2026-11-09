//! Windows macOS reports gone and then back with the same id (busy app, accessibility element
//! replaced after a display change) go back where they were, not to the focused workspace.

mod common;

use common::*;
use windoz_types::PlatformEvent;

fn setup() -> Harness {
    let mut h = Harness::with_config(USER_CONFIG);
    h.start(
        vec![laptop()],
        vec![
            app(100, "com.mitchellh.ghostty", "Ghostty"),
            app(200, "com.google.Chrome", "Google Chrome"),
            app(300, "com.tinyspeck.slackmacgap", "Slack"),
        ],
        vec![
            win(1, 100, "term"),
            win(2, 200, "chrome"),
            win(3, 300, "slack"),
            win(4, 200, "chrome 2"),
        ],
        Some(1),
    );
    h.ok("move-node-to-workspace --window-id 3 A");
    h.ok("move-node-to-workspace --window-id 2 3");
    h.ok("move-node-to-workspace --window-id 4 3");
    h
}

#[test]
fn window_reported_gone_and_back_returns_to_its_workspace() {
    let mut h = setup();
    assert_eq!(h.focused_ws(), "1");
    h.close(3);
    // Activating Slack rediscovers the same window.
    h.open(win(3, 300, "slack"));
    assert_eq!(h.workspace_of(3).as_deref(), Some("A"), "not pulled onto 1");
    assert_eq!(h.dfs("1"), vec![1]);
    assert!(
        h.placement_logs()
            .iter()
            .any(|l| l == "window came back com.tinyspeck.slackmacgap (3): -> A"),
        "{:?}",
        h.placement_logs()
    );
}

#[test]
fn returning_window_keeps_its_position() {
    let mut h = setup();
    h.ok("focus --window-id 4");
    h.ok("move left");
    assert_eq!(h.dfs("3"), vec![4, 2]);
    h.close(4);
    h.open(win(4, 200, "chrome 2"));
    assert_eq!(h.dfs("3"), vec![4, 2], "same spot, not appended");
}

#[test]
fn many_windows_dropped_at_once_all_go_back() {
    let mut h = setup();
    // A resync whose snapshot misses slow apps drops their windows; they're reported late.
    h.event(PlatformEvent::Snapshot {
        monitors: vec![laptop()],
        apps: vec![app(100, "com.mitchellh.ghostty", "Ghostty")],
        windows: vec![win(1, 100, "term")],
        focused_window: Some(1),
        focused_app: Some(100),
    });
    assert_eq!(h.workspace_of(2), None);
    for w in [win(2, 200, "chrome"), win(3, 300, "slack"), win(4, 200, "chrome 2")] {
        h.event(PlatformEvent::WindowCreated(w));
    }
    assert_eq!(h.dfs("1"), vec![1], "nothing piles up on the focused workspace");
    assert_eq!(h.workspace_of(2).as_deref(), Some("3"));
    assert_eq!(h.workspace_of(4).as_deref(), Some("3"));
    assert_eq!(h.workspace_of(3).as_deref(), Some("A"));
}

#[test]
fn genuinely_new_windows_still_use_app_memory() {
    let mut h = setup();
    h.open(win(9, 200, "chrome 3"));
    assert_eq!(h.workspace_of(9).as_deref(), Some("3"));
}
