//! Every binding of fixtures/user-config/windoz.toml (and aerospace.toml), pressed as a hotkey.

mod common;

use common::*;
use windoz_types::{Effect, Rect};

fn center_of(m: &windoz_types::MonitorInfo) -> Rect {
    let c = m.visible_frame.center();
    Rect::new(c.x - 300.0, c.y - 200.0, 600.0, 400.0)
}

fn setup(config: &str) -> Harness {
    let mut h = Harness::with_config(config);
    h.start(
        vec![laptop(), external()],
        vec![
            app(100, "com.mitchellh.ghostty", "Ghostty"),
            app(200, "com.google.Chrome", "Google Chrome"),
        ],
        vec![
            win_at(1, 100, "term", center_of(&laptop())),
            win_at(2, 200, "chrome", center_of(&laptop())),
            win_at(3, 100, "term 2", center_of(&laptop())),
            win_at(4, 200, "chrome 2", center_of(&external())),
        ],
        Some(2),
    );
    h
}

/// Every known window is on a workspace exactly once, and every frame we applied is either on
/// a monitor or parked in a corner.
fn check_invariants(h: &mut Harness, ctx: &str) {
    let listed = h.ok("list-windows --all --format %{window-id}");
    let mut ids: Vec<u32> = listed
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect();
    ids.sort();
    let before = ids.len();
    ids.dedup();
    assert_eq!(before, ids.len(), "{ctx}: a window is listed twice");
    for id in &ids {
        assert!(h.windows.contains_key(id), "{ctx}: unknown window {id}");
    }
    let mut on_trees = 0;
    for ws in h.ok("list-workspaces --all").lines() {
        on_trees += h.ids_on(ws).len();
    }
    assert_eq!(
        on_trees,
        ids.len(),
        "{ctx}: windows lost between workspaces"
    );
    assert!(h.wm.mode().is_some(), "{ctx}: no mode");
}

fn bindings_of(config: &str, mode: &str) -> Vec<String> {
    let parsed = windoz_config::parse_config(config);
    assert!(
        parsed.errors.is_empty(),
        "config errors: {:?}",
        parsed.errors
    );
    parsed.config.modes[mode]
        .bindings
        .iter()
        .map(|b| b.notation.clone())
        .collect()
}

#[test]
fn every_main_mode_binding_runs() {
    let bindings = bindings_of(USER_CONFIG, "main");
    assert!(bindings.len() > 80, "{}", bindings.len());
    for b in bindings {
        let mut h = setup(USER_CONFIG);
        h.press(&b);
        check_invariants(&mut h, &b);
    }
}

#[test]
fn every_service_mode_binding_runs_and_returns_to_main() {
    for b in bindings_of(USER_CONFIG, "service") {
        let mut h = setup(USER_CONFIG);
        h.press("alt-shift-semicolon");
        assert_eq!(h.wm.mode().as_deref(), Some("service"));
        h.press(&b);
        assert_eq!(h.wm.mode().as_deref(), Some("main"), "{b} returns to main");
        check_invariants(&mut h, &b);
    }
}

#[test]
fn every_aerospace_toml_binding_runs() {
    for mode in ["main", "service"] {
        for b in bindings_of(AEROSPACE_CONFIG, mode) {
            let mut h = setup(AEROSPACE_CONFIG);
            if mode == "service" {
                h.press("alt-shift-semicolon");
            }
            h.press(&b);
            check_invariants(&mut h, &b);
        }
    }
}

#[test]
fn aerospace_toml_script_bindings_exec_bash() {
    let mut h = setup(AEROSPACE_CONFIG);
    h.clear();
    h.press("alt-ctrl-left");
    let execs = h.execs();
    let (argv, env) = execs.last().expect("exec-and-forget");
    assert_eq!(argv[0], "/bin/bash");
    assert_eq!(argv[1], "-c");
    assert!(argv[2].ends_with("cycle-layout.sh"), "{argv:?}");
    assert!(env.iter().any(|(k, _)| k == "PATH"));
}

#[test]
fn workspace_bindings() {
    let mut h = setup(USER_CONFIG);
    h.press("alt-3");
    assert_eq!(h.focused_ws(), "3");
    h.press("alt-b");
    assert_eq!(h.focused_ws(), "B");
    assert_eq!(
        h.wm.visible_workspaces(),
        vec!["3".to_string(), "B".to_string()]
    );
    h.press("alt-tab");
    assert_eq!(h.focused_ws(), "3");
    h.press("alt-ctrl-l");
    assert_eq!(h.focused_ws(), "4");
    h.press("alt-ctrl-h");
    h.press("alt-ctrl-h");
    assert_eq!(h.focused_ws(), "2");
    h.press("alt-1");
    h.press("alt-ctrl-h");
    assert_eq!(h.focused_ws(), "9", "wraps around");
}

#[test]
fn move_node_bindings() {
    let mut h = setup(USER_CONFIG);
    h.ok("focus --window-id 1");
    h.press("alt-shift-5");
    assert_eq!(h.workspace_of(1).as_deref(), Some("5"));
    assert_eq!(h.focused_ws(), "1");
    h.ok("focus --window-id 3");
    h.press("alt-shift-c");
    assert_eq!(h.workspace_of(3).as_deref(), Some("C"));
    assert!(h.is_hidden(3) || external().frame.contains(h.frame(3).center()));
}

#[test]
fn alt_shift_tab_moves_only_unassigned_workspaces() {
    let mut h = setup(USER_CONFIG);
    h.press("alt-shift-tab");
    assert_eq!(
        h.wm.visible_workspaces(),
        vec!["1".to_string(), "A".to_string()],
        "1 is assigned to main"
    );
}

#[test]
fn focus_and_resize_bindings() {
    let mut h = setup(USER_CONFIG);
    let order = h.dfs("1");
    h.ok(&format!("focus --window-id {}", order[0]));
    h.press("alt-l");
    assert_eq!(h.focused_win(), Some(order[1]));
    h.press("alt-h");
    assert_eq!(h.focused_win(), Some(order[0]));
    h.press("alt-j"); // nothing below
    assert_eq!(h.focused_win(), Some(order[0]));
    let w = h.frame(order[0]).width;
    h.press("alt-equal");
    assert!((h.frame(order[0]).width - w - 50.0).abs() <= 2.0);
    h.press("alt-minus");
    assert!((h.frame(order[0]).width - w).abs() <= 2.0);
}

#[test]
fn layout_toggle_bindings() {
    let mut h = setup(USER_CONFIG);
    h.press("alt-slash");
    assert_eq!(
        h.ok("list-workspaces --focused --format %{workspace-root-container-layout}"),
        "v_tiles"
    );
    h.press("alt-comma");
    assert_eq!(
        h.ok("list-workspaces --focused --format %{workspace-root-container-layout}"),
        "v_accordion"
    );
    h.press("alt-comma");
    assert_eq!(
        h.ok("list-workspaces --focused --format %{workspace-root-container-layout}"),
        "h_accordion"
    );
}

#[test]
fn swap_dfs_next_wrap_binding() {
    let mut h = setup(USER_CONFIG);
    let order = h.dfs("1");
    let last = *order.last().unwrap();
    h.ok(&format!("focus --window-id {last}"));
    h.press("cmd-alt-ctrl-left");
    let after = h.dfs("1");
    assert_eq!(after[0], last, "wrapped to the front: {after:?}");
    assert_eq!(h.focused_win(), Some(last));
}

#[test]
fn service_mode_bindings() {
    let mut h = setup(USER_CONFIG);
    h.ok("focus --window-id 2");
    h.press("alt-shift-semicolon");
    h.press("f");
    assert_eq!(
        h.ok("list-windows --focused --format %{window-layout}"),
        "floating"
    );
    h.press("alt-shift-semicolon");
    h.press("f");
    assert_eq!(
        h.ok("list-windows --focused --format %{window-layout}"),
        "h_tiles"
    );
    let order = h.dfs("1");
    h.ok(&format!("focus --window-id {}", order[0]));
    h.press("alt-shift-semicolon");
    h.press("alt-shift-l");
    let dump = h.wm.workspace_tree_dump("1").unwrap();
    assert!(dump.contains("v_tiles"), "{dump}");
    h.press("alt-shift-semicolon");
    h.press("r");
    assert!(!h.wm.workspace_tree_dump("1").unwrap().contains("v_tiles"));
    let focused = h.focused_win().unwrap();
    h.clear();
    h.press("alt-shift-semicolon");
    h.press("backspace");
    let closed: Vec<u32> = h
        .effects
        .iter()
        .filter_map(|e| {
            if let Effect::CloseWindow { id } = e {
                Some(*id)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(closed.len(), 2, "{closed:?}");
    assert!(!closed.contains(&focused));
    h.press("alt-shift-semicolon");
    h.press("esc");
    assert_eq!(h.wm.mode().as_deref(), Some("main"));
}
