//! Property test: random command/event sequences never lose a window, never list one twice,
//! and visible tiled windows always stay inside their monitor.

mod common;

use common::*;
use proptest::prelude::*;
use windoz_types::{PlatformEvent, Rect};

const COMMANDS: &[&str] = &[
    "focus left",
    "focus right",
    "focus up",
    "focus down",
    "focus dfs-next",
    "focus --boundaries all-monitors-outer-frame right",
    "focus --boundaries all-monitors-outer-frame left",
    "move left",
    "move right",
    "move up",
    "move down",
    "move --boundaries all-monitors-outer-frame right",
    "swap dfs-next --wrap-around",
    "join-with left",
    "join-with down",
    "layout tiles horizontal vertical",
    "layout accordion horizontal vertical",
    "layout floating tiling",
    "flatten-workspace-tree",
    "balance-sizes",
    "resize smart +50",
    "resize smart -50",
    "fullscreen",
    "workspace 1",
    "workspace 2",
    "workspace A",
    "workspace --wrap-around next",
    "workspace-back-and-forth",
    "move-node-to-workspace 2",
    "move-node-to-workspace A",
    "move-node-to-monitor --wrap-around next",
    "move-workspace-to-monitor --wrap-around next",
    "summon-workspace 3",
    "layout-preset --cycle",
    "layout-preset custom",
    "macos-native-minimize",
    "focus-back-and-forth",
];

#[derive(Debug, Clone)]
enum Op {
    Cmd(usize),
    Open(u32),
    Close(u32),
    Offscreen(Vec<bool>),
    Deminimize(u32),
    Unplug,
    Plug,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0..COMMANDS.len()).prop_map(Op::Cmd),
        1 => (10u32..20).prop_map(Op::Open),
        1 => (1u32..20).prop_map(Op::Close),
        1 => proptest::collection::vec(any::<bool>(), 20).prop_map(Op::Offscreen),
        1 => (1u32..20).prop_map(Op::Deminimize),
        1 => Just(Op::Unplug),
        1 => Just(Op::Plug),
    ]
}

fn check(h: &mut Harness) -> Result<(), TestCaseError> {
    let listed = h.ok("list-windows --all --format %{window-id}");
    let mut ids: Vec<u32> = listed
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect();
    let n = ids.len();
    ids.sort();
    ids.dedup();
    prop_assert_eq!(n, ids.len(), "window listed twice");
    // Every known, non-minimized window is listed.
    for (id, w) in &h.windows {
        let minimized = h.wm.window_workspace(*id).is_none();
        if !minimized && !w.is_minimized {
            prop_assert!(ids.contains(id), "window {} lost", id);
        }
    }
    // Visible tiled windows are inside their monitor.
    let visible = h.wm.visible_workspaces();
    for ws in visible {
        for id in h.dfs(&ws) {
            let f = h.frame(id);
            let inside_any = h.monitors.iter().any(|m| inside(&f, &m.visible_frame));
            prop_assert!(
                inside_any,
                "window {} at {:?} on visible workspace {}",
                id,
                f,
                ws
            );
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, .. ProptestConfig::default() })]
    #[test]
    fn no_command_sequence_loses_windows(ops in proptest::collection::vec(op(), 1..40)) {
        let mut h = Harness::with_config(USER_CONFIG);
        let c = laptop().visible_frame.center();
        h.start(
            vec![laptop(), external()],
            vec![app(1, "a", "A"), app(2, "b", "B")],
            (1..=4).map(|i| win_at(i, (i % 2 + 1) as i32, &format!("w{i}"), Rect::new(c.x - 100.0, c.y - 100.0, 200.0, 200.0))).collect(),
            Some(1),
        );
        for o in ops {
            match o {
                Op::Cmd(i) => { h.cli(COMMANDS[i]); }
                Op::Open(id) => { if !h.windows.contains_key(&id) { h.open(win(id, (id % 2 + 1) as i32, &format!("w{id}"))); } }
                Op::Close(id) => { if h.windows.contains_key(&id) { h.close(id); } }
                Op::Offscreen(flags) => {
                    let on: Vec<u32> = h.windows.keys().copied().filter(|id| flags[(*id as usize) % 20]).collect();
                    h.event(PlatformEvent::OnScreenChanged { on_screen: on });
                }
                Op::Deminimize(id) => {
                    if h.windows.contains_key(&id) {
                        h.windows.get_mut(&id).unwrap().is_minimized = false;
                        h.event(PlatformEvent::WindowDeminimized { id });
                    }
                }
                Op::Unplug => { h.monitors = vec![laptop()]; h.event(PlatformEvent::MonitorsChanged(vec![laptop()])); }
                Op::Plug => { h.monitors = vec![laptop(), external()]; h.event(PlatformEvent::MonitorsChanged(vec![laptop(), external()])); }
            }
            check(&mut h)?;
        }
    }
}
