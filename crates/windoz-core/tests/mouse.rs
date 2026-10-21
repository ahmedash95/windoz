//! Mouse drags (move → swap / other monitor, resize → weights) and focus-follows-mouse.

mod common;

use common::*;
use windoz_types::{Effect, PlatformEvent, Point, Rect};

fn center_of(m: &windoz_types::MonitorInfo) -> Rect {
    let c = m.visible_frame.center();
    Rect::new(c.x - 300.0, c.y - 200.0, 600.0, 400.0)
}

fn setup(config: &str) -> Harness {
    let mut h = Harness::with_config(config);
    h.start(
        vec![laptop(), external()],
        vec![app(1, "a", "A")],
        vec![
            win_at(1, 1, "one", center_of(&laptop())),
            win_at(2, 1, "two", center_of(&laptop())),
            win_at(3, 1, "ext", center_of(&external())),
        ],
        Some(1),
    );
    h
}

fn drag(h: &mut Harness, id: u32, to: Rect, mouse_up_at: Point) {
    h.windows.get_mut(&id).unwrap().frame = to;
    let out = h.event(PlatformEvent::WindowFrameChanged {
        id,
        frame: to,
        mouse_down: true,
    });
    assert!(
        out.effects
            .iter()
            .all(|e| !matches!(e, Effect::SetFrame { id: x, .. } if *x == id)),
        "no fighting the user mid-drag"
    );
    h.event(PlatformEvent::MouseUp {
        position: mouse_up_at,
    });
}

#[test]
fn dropping_a_window_on_another_swaps_them() {
    let mut h = setup(SIMPLE_CONFIG);
    let order = h.dfs("1");
    let (a, b) = (order[0], order[1]);
    let target = h.frame(b);
    let mut moved = h.frame(a);
    moved.x += 200.0;
    drag(&mut h, a, moved, target.center());
    assert_eq!(h.dfs("1"), vec![b, a]);
    assert_eq!(h.frame(a), target, "snapped into the other slot");
}

#[test]
fn dropping_on_another_monitor_moves_the_window_there() {
    let mut h = setup(SIMPLE_CONFIG);
    let a = h.dfs("1")[0];
    let ext_ws = h.wm.visible_workspaces()[1].clone();
    let target = h.frame(3);
    let mut moved = h.frame(a);
    moved.x = target.x + 10.0;
    drag(
        &mut h,
        a,
        moved,
        Point {
            x: target.max_x() - 20.0,
            y: target.center().y,
        },
    );
    assert_eq!(h.workspace_of(a).as_deref(), Some(ext_ws.as_str()));
    assert_eq!(
        h.dfs(&ext_ws),
        vec![3, a],
        "inserted after the window it was dropped on"
    );
    assert!(external().frame.contains(h.frame(a).center()));
}

#[test]
fn resizing_with_the_mouse_changes_weights() {
    let mut h = setup(SIMPLE_CONFIG);
    let order = h.dfs("1");
    let (a, b) = (order[0], order[1]);
    let fa = h.frame(a);
    let fb = h.frame(b);
    let resized = Rect::new(fa.x, fa.y, fa.width + 100.0, fa.height);
    drag(
        &mut h,
        a,
        resized,
        Point {
            x: resized.max_x(),
            y: resized.center().y,
        },
    );
    assert!(
        (h.frame(a).width - (fa.width + 100.0)).abs() <= 2.0,
        "{:?}",
        h.frame(a)
    );
    assert!(
        (h.frame(b).width - (fb.width - 100.0)).abs() <= 2.0,
        "{:?}",
        h.frame(b)
    );
}

#[test]
fn floating_window_dragged_to_another_monitor_changes_workspace() {
    let mut h = setup(SIMPLE_CONFIG);
    h.open(dialog(9, 1, "dlg"));
    assert_eq!(h.workspace_of(9).as_deref(), Some("1"));
    let ext_ws = h.wm.visible_workspaces()[1].clone();
    let to = Rect::new(2000.0, 300.0, 400.0, 300.0);
    h.windows.get_mut(&9).unwrap().frame = to;
    let out = h.event(PlatformEvent::WindowFrameChanged {
        id: 9,
        frame: to,
        mouse_down: true,
    });
    assert_eq!(h.workspace_of(9).as_deref(), Some(ext_ws.as_str()));
    assert!(
        out.effects
            .iter()
            .all(|e| !matches!(e, Effect::SetFrame { id: 9, .. })),
        "{:?}",
        out.effects
    );
}

#[test]
fn focus_follows_mouse() {
    let cfg = format!("focus-follows-mouse.enabled = true\n{SIMPLE_CONFIG}");
    let mut h = setup(&cfg);
    assert!(h.effects.contains(&Effect::SetMouseMoveTracking(true)));
    let b = h.dfs("1")[1];
    let p = h.frame(b).center();
    h.clear();
    h.event(PlatformEvent::MouseMoved { position: p });
    assert_eq!(h.focused_win(), Some(b));
    assert!(h.effects.contains(&Effect::FocusWindow { id: b }));
    // Over the external monitor's window.
    let p = h.frame(3).center();
    h.event(PlatformEvent::MouseMoved { position: p });
    assert_eq!(h.focused_win(), Some(3));
}

#[test]
fn mouse_moves_are_ignored_without_focus_follows_mouse() {
    let mut h = setup(SIMPLE_CONFIG);
    assert!(h.effects.contains(&Effect::SetMouseMoveTracking(false)));
    let before = h.focused_win();
    let p = h.frame(3).center();
    h.event(PlatformEvent::MouseMoved { position: p });
    assert_eq!(h.focused_win(), before);
}
