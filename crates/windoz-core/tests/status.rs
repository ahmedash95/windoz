//! Menu-bar status: which workspaces are listed and how they're flagged.

mod common;

use common::*;
use windoz_core::{Notice, WorkspaceStatus};

fn last_status(h: &Harness) -> Vec<WorkspaceStatus> {
    h.notices
        .iter()
        .rev()
        .find_map(|n| match n {
            Notice::Status { workspaces, .. } => Some(workspaces.clone()),
            _ => None,
        })
        .expect("a status notice")
}

fn names(ws: &[WorkspaceStatus]) -> Vec<&str> {
    ws.iter().map(|w| w.name.as_str()).collect()
}

fn started(monitors: Vec<windoz_types::MonitorInfo>) -> Harness {
    let mut h = Harness::with_config(USER_CONFIG);
    h.start(
        monitors,
        vec![
            app(100, "com.example.term", "Term"),
            app(200, "com.example.web", "Web"),
        ],
        vec![
            win(1, 100, "term"),
            win(2, 200, "web"),
            win(3, 100, "term 2"),
        ],
        Some(1),
    );
    h
}

#[test]
fn lists_non_empty_workspaces_and_hides_empty_persistent_ones() {
    let mut h = started(vec![laptop()]);
    h.ok("move-node-to-workspace --window-id 2 4");
    h.ok("move-node-to-workspace --window-id 3 B");
    let ws = last_status(&h);
    // 31 persistent workspaces exist, but only the ones with windows are listed.
    assert_eq!(names(&ws), vec!["1", "4", "B"]);
    let one = &ws[0];
    assert!(one.focused && one.visible);
    assert_eq!(one.window_count, 1);
    assert!(!ws[1].focused && !ws[1].visible);
}

#[test]
fn focused_workspace_is_listed_even_when_empty() {
    let mut h = started(vec![laptop()]);
    h.ok("workspace 7");
    let ws = last_status(&h);
    assert_eq!(names(&ws), vec!["1", "7"]);
    assert!(ws.iter().find(|w| w.name == "7").unwrap().focused);
    assert_eq!(ws.iter().find(|w| w.name == "7").unwrap().window_count, 0);

    // Leaving it empty drops it from the list again.
    h.ok("workspace 1");
    assert_eq!(names(&last_status(&h)), vec!["1"]);
}

#[test]
fn status_follows_window_moves_and_closes() {
    let mut h = started(vec![laptop()]);
    h.ok("move-node-to-workspace --window-id 2 C");
    assert_eq!(names(&last_status(&h)), vec!["1", "C"]);
    h.close(2);
    assert_eq!(names(&last_status(&h)), vec!["1"]);
}

#[test]
fn visible_workspace_on_second_monitor_is_flagged_with_its_monitor() {
    let mut h = started(vec![laptop(), external()]);
    h.ok("move-node-to-workspace --window-id 2 A");
    let ws = last_status(&h);
    let a = ws.iter().find(|w| w.name == "A").expect("A listed");
    assert!(a.visible && !a.focused);
    assert_ne!(
        a.monitor_id,
        ws.iter().find(|w| w.name == "1").unwrap().monitor_id
    );
}
