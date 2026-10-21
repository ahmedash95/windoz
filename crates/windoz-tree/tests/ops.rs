//! Unit tests per operation. Many are ported from AeroSpace's own tests
//! (Sources/AppBundleTests/command/*Test.swift, tree/TreeNodeTest.swift; MIT), which run with
//! both normalizations disabled.

mod common;

use common::*;
use windoz_tree::{
    ContainerTarget, InsertPosition, MoveOutcome, NormalizeOpts, ResizeAxis, ResizeBy,
    SnapshotNode, TreeSnapshot, WorkspaceTree,
};
use windoz_types::{ContainerLayout, Direction, Orientation, Point};

use ContainerLayout::*;
use Direction::*;
use Orientation::*;

fn win(id: u32, weight: f64) -> SnapshotNode {
    SnapshotNode::Window { id, weight }
}

fn cont(
    layout: ContainerLayout,
    orientation: Orientation,
    weight: f64,
    children: Vec<SnapshotNode>,
) -> SnapshotNode {
    SnapshotNode::Container {
        layout,
        orientation,
        weight,
        children,
    }
}

fn from_root(root: SnapshotNode) -> WorkspaceTree {
    let mut t = WorkspaceTree::from_snapshot(
        &TreeSnapshot {
            root,
            floating: vec![],
            fullscreen: None,
        },
        &|_| true,
    );
    t.set_normalize_opts(NORM_OFF);
    t
}

// ---------------------------------------------------------------- membership & queries

#[test]
fn new_tree_is_empty_with_requested_root() {
    let t = WorkspaceTree::new(Accordion, Vertical);
    assert!(t.is_empty());
    assert_eq!(t.root_layout(), (Accordion, Vertical));
    assert_eq!(t.dump(), "v_accordion");
    assert_eq!(t.most_recent_window(), None);
}

#[test]
fn insert_positions() {
    let mut t = WorkspaceTree::new(Tiles, Horizontal);
    t.insert_tiling(1, InsertPosition::AppendToRoot);
    t.insert_tiling(2, InsertPosition::AppendToRoot);
    t.insert_tiling(3, InsertPosition::After(1));
    t.insert_tiling(4, InsertPosition::Before(1));
    t.insert_tiling(5, InsertPosition::After(99)); // unknown anchor: append to root
    assert_eq!(t.tiling_windows(), vec![4, 1, 3, 2, 5]);
    assert_eq!(t.dfs_index(3), Some(2));
    assert_eq!(
        t.most_recent_window(),
        Some(5),
        "AeroSpace marks a freshly bound window as most recent"
    );
}

#[test]
fn insert_after_window_in_nested_container_goes_into_that_container() {
    let (mut t, _) = tree(
        "
        h_tiles
        ├── window 1
        └── v_tiles
            ├── window 2
            └── window 3
        ",
    );
    t.insert_tiling(4, InsertPosition::After(2));
    assert_dump(
        &t,
        "
        h_tiles
        ├── window 1
        └── v_tiles
            ├── window 2
            ├── window 4
            └── window 3
        ",
    );
}

#[test]
fn new_window_weight_is_the_average_of_its_siblings() {
    let mut t = from_root(cont(
        Tiles,
        Horizontal,
        1.0,
        vec![win(1, 300.0), win(2, 900.0)],
    ));
    t.insert_tiling(3, InsertPosition::AppendToRoot);
    assert_eq!(t.window_weight(3), Some(600.0));
}

#[test]
fn reinserting_moves_instead_of_duplicating() {
    let mut t = WorkspaceTree::new(Tiles, Horizontal);
    t.insert_tiling(1, InsertPosition::AppendToRoot);
    t.insert_tiling(2, InsertPosition::AppendToRoot);
    t.insert_floating(1, r(0.0, 0.0, 10.0, 10.0));
    assert_eq!(t.all_windows(), vec![2, 1]);
    assert!(t.is_floating(1));
    t.insert_tiling(1, InsertPosition::Before(2));
    assert_eq!(t.all_windows(), vec![1, 2]);
    assert!(!t.is_floating(1));
}

#[test]
fn remove_reports_presence() {
    let (mut t, _) = tree("h_tiles\n├── window 1\n└── window 2\nfloating\n└── window 3 [1 2 3 4]");
    assert!(t.remove(3));
    assert!(t.remove(1));
    assert!(!t.remove(1));
    assert_eq!(t.all_windows(), vec![2]);
    assert!(!t.is_empty());
    assert!(t.remove(2));
    assert!(t.is_empty());
}

#[test]
fn container_layout_queries() {
    let (t, _) = tree(
        "
        h_tiles
        ├── window 1
        └── v_accordion
            └── window 2
        floating
        └── window 3 [0 0 10 10]
        ",
    );
    assert_eq!(
        t.container_layout(ContainerTarget::Root),
        Some((Tiles, Horizontal))
    );
    assert_eq!(
        t.container_layout(ContainerTarget::ParentOf(1)),
        Some((Tiles, Horizontal))
    );
    assert_eq!(
        t.container_layout(ContainerTarget::ParentOf(2)),
        Some((Accordion, Vertical))
    );
    assert_eq!(t.container_layout(ContainerTarget::ParentOf(3)), None);
    assert_eq!(t.container_layout(ContainerTarget::ParentOf(42)), None);
}

#[test]
fn floating_round_trip_through_tiling() {
    let (mut t, _) = tree(
        "
        h_tiles
        ├── window 1
        └── window 2 (focused)
        ",
    );
    t.make_floating(1, r(5.0, 5.0, 100.0, 100.0));
    assert_eq!(t.floating_windows(), vec![1]);
    assert_eq!(t.floating_frame(1), Some(r(5.0, 5.0, 100.0, 100.0)));
    t.set_floating_frame(1, r(6.0, 6.0, 50.0, 50.0));
    assert_eq!(t.floating_frame(1), Some(r(6.0, 6.0, 50.0, 50.0)));
    // The floating window is the most recent one: AeroSpace then appends it to the root.
    t.make_tiling(1);
    assert_eq!(t.tiling_windows(), vec![2, 1]);
    assert!(t.floating_windows().is_empty());
}

#[test]
fn make_tiling_goes_next_to_the_most_recent_tiling_window() {
    let (mut t, _) = tree(
        "
        h_tiles
        ├── window 1
        └── window 2
        floating
        └── window 3 [0 0 10 10]
        ",
    );
    t.mark_focused(1);
    t.make_tiling(3);
    assert_eq!(t.tiling_windows(), vec![1, 3, 2]);
}

#[test]
fn most_recent_window_follows_focus_including_floating() {
    let (mut t, _) =
        tree("h_tiles\n├── window 1\n└── window 2\nfloating\n└── window 3 [0 0 10 10]");
    assert_eq!(
        t.most_recent_window(),
        Some(1),
        "snapshot trees start with the first window"
    );
    t.mark_focused(2);
    assert_eq!(t.most_recent_window(), Some(2));
    t.mark_focused(3);
    assert_eq!(t.most_recent_window(), Some(3));
    t.remove(3);
    assert_eq!(t.most_recent_window(), Some(2));
}

// ---------------------------------------------------------------- move (MoveCommandTest.swift)

#[test]
fn move_swap_windows() {
    let (mut t, f) = tree("h_tiles\n├── window 1 (focused)\n└── window 2");
    t.move_window(f, Right, true);
    assert_eq!(t.tiling_windows(), vec![2, 1]);
}

#[test]
fn move_into_finds_top_most_container_with_right_orientation() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── window 0
        ├── window 1 (focused)
        └── h_tiles
            └── h_tiles
                └── window 2
        ",
    );
    t.move_window(f, Right, true);
    assert_tree(
        &t,
        f,
        "
        h_tiles
        ├── window 0
        └── h_tiles
            ├── window 1 (focused)
            └── h_tiles
                └── window 2
        ",
    );
}

#[test]
fn move_in_descends_into_mru_child() {
    let (mut t, _) = tree(
        "
        h_tiles
        ├── window 0
        ├── window 1
        └── v_tiles
            ├── h_tiles
            │   ├── window 2
            │   └── window 3
            └── window 4
        ",
    );
    t.mark_focused(3);
    t.mark_focused(1);
    t.move_window(1, Right, true);
    assert_dump(
        &t,
        "
        h_tiles
        ├── window 0
        └── v_tiles
            ├── h_tiles
            │   ├── window 1
            │   ├── window 2
            │   └── window 3
            └── window 4
        ",
    );
}

#[test]
fn move_swap_preserves_weights() {
    let mut t = from_root(cont(Tiles, Horizontal, 1.0, vec![win(1, 1.0), win(2, 2.0)]));
    t.move_window(2, Left, true);
    assert_eq!(t.tiling_windows(), vec![2, 1]);
    assert_eq!(t.window_weight(2), Some(2.0));
    assert_eq!(t.window_weight(1), Some(1.0));
}

#[test]
fn move_in_gets_auto_weight() {
    let mut t = from_root(cont(
        Tiles,
        Horizontal,
        1.0,
        vec![
            win(0, 1.0),
            win(1, 2.0),
            cont(Tiles, Vertical, 1.0, vec![win(2, 1.0)]),
        ],
    ));
    t.move_window(1, Right, true);
    assert_eq!(t.window_weight(2), Some(1.0));
    assert_eq!(t.window_weight(1), Some(1.0));
}

#[test]
fn move_stops_at_root_edges_without_implicit_container() {
    let before = "h_tiles\n├── window 1 (focused)\n├── window 2\n└── window 3";
    let (mut t, f) = tree(before);
    assert_eq!(t.move_window(f, Left, false), MoveOutcome::AtBoundary);
    assert_eq!(t.move_window(f, Up, false), MoveOutcome::AtBoundary);
    assert_tree(&t, f, before);
}

#[test]
fn move_left_inside_root_is_not_a_boundary() {
    let (mut t, f) = tree("h_tiles\n├── window 1\n├── window 2 (focused)\n└── window 3");
    assert_eq!(t.move_window(f, Left, false), MoveOutcome::Moved);
    assert_eq!(t.tiling_windows(), vec![2, 1, 3]);
}

#[test]
fn move_out_of_inner_node_is_not_a_boundary() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── window 1
        └── v_tiles
            ├── window 2 (focused)
            └── window 3
        ",
    );
    assert_eq!(t.move_window(f, Right, false), MoveOutcome::Moved);
    assert_tree(
        &t,
        f,
        "
        h_tiles
        ├── window 1
        ├── v_tiles
        │   └── window 3
        └── window 2 (focused)
        ",
    );
}

#[test]
fn move_out_with_normalization_right_and_left() {
    for (dir, focused, expected) in [(Right, 2, vec![1, 2]), (Left, 1, vec![1, 2])] {
        let (mut t, _) = tree("h_tiles\n├── window 1\n└── window 2");
        t.mark_focused(focused);
        assert_eq!(t.move_window(focused, dir, true), MoveOutcome::Moved);
        t.normalize(NORM_ON);
        assert_eq!(t.tiling_windows(), expected);
        assert_eq!(t.root_layout(), (Tiles, Horizontal));
        assert_eq!(t.most_recent_window(), Some(focused));
    }
}

#[test]
fn move_floating_window_is_not_supported() {
    let (mut t, _) = tree("h_tiles\n└── window 1\nfloating\n└── window 2 [0 0 10 10]");
    assert_eq!(t.move_window(2, Right, true), MoveOutcome::AtBoundary);
    assert_eq!(t.move_window(42, Right, true), MoveOutcome::AtBoundary);
    assert_eq!(t.all_windows(), vec![1, 2]);
}

#[test]
fn move_down_in_vertical_root_from_nested_horizontal() {
    let (mut t, f) = tree(
        "
        v_tiles
        ├── h_tiles
        │   ├── window 1
        │   └── window 2 (focused)
        └── window 3
        ",
    );
    t.move_window(f, Down, true);
    assert_tree(
        &t,
        f,
        "
        v_tiles
        ├── h_tiles
        │   └── window 1
        ├── window 2 (focused)
        └── window 3
        ",
    );
}

#[test]
fn move_makes_window_most_recent() {
    let (mut t, _) = tree("h_tiles\n├── window 1\n└── window 2");
    t.move_window(2, Left, true);
    assert_eq!(t.most_recent_window(), Some(2));
}

// ---------------------------------------------------------------- focus (FocusCommandTest.swift)

#[test]
fn focus_along_and_across_orientation() {
    let (t, f) = tree("h_tiles\n├── window 1 (focused)\n└── window 2");
    assert_eq!(t.neighbor(f, Right, false), Some(2));
    assert_eq!(t.neighbor(f, Left, false), None);
    assert_eq!(t.neighbor(2, Up, false), None);
    assert_eq!(t.neighbor(2, Down, false), None);
}

#[test]
fn focus_wrapping_uses_edge_window() {
    let (t, f) = tree("h_tiles\n├── window 1 (focused)\n└── window 2");
    assert_eq!(t.neighbor(f, Left, false), None);
    assert_eq!(t.edge_window(Left.opposite()), Some(2));
    assert_eq!(t.edge_window(Right.opposite()), Some(1));
}

#[test]
fn focus_find_mru_leaf() {
    let (mut t, _) = tree(
        "
        h_tiles
        ├── window 1
        └── v_tiles
            ├── h_tiles
            │   ├── window 2
            │   └── window 5
            └── window 3
        ",
    );
    t.mark_focused(3);
    t.mark_focused(1);
    assert_eq!(t.neighbor(1, Right, false), Some(3));

    t.mark_focused(2);
    t.mark_focused(1);
    assert_eq!(t.neighbor(1, Right, false), Some(2));

    t.mark_focused(3);
    t.mark_focused(5);
    t.mark_focused(1);
    assert_eq!(
        t.neighbor(1, Right, false),
        Some(2),
        "snaps to the left edge of the horizontal container"
    );
}

#[test]
fn focus_outside_of_the_container() {
    for inner in ["v_tiles", "h_tiles"] {
        let (t, f) = tree(&format!(
            "h_tiles\n├── window 1\n└── {inner}\n    └── window 2 (focused)"
        ));
        assert_eq!(t.neighbor(f, Left, false), Some(1));
    }
}

#[test]
fn focus_dfs_relative() {
    let (t, _) = tree(
        "
        h_tiles
        ├── v_tiles
        │   ├── window 1 (focused)
        │   └── h_tiles
        │       ├── window 2
        │       └── window 3
        └── window 4
        ",
    );
    assert_eq!(t.dfs_neighbor(1, true, false), Some(2));
    assert_eq!(t.dfs_neighbor(2, true, false), Some(3));
    assert_eq!(t.dfs_neighbor(3, true, false), Some(4));
    assert_eq!(t.dfs_neighbor(4, true, false), None);
    assert_eq!(t.dfs_neighbor(4, true, true), Some(1));
    assert_eq!(t.dfs_neighbor(3, false, false), Some(2));
    assert_eq!(t.dfs_neighbor(1, false, false), None);
    assert_eq!(t.dfs_neighbor(1, false, true), Some(4));
    assert_eq!(t.dfs_index(4), Some(3));
}

#[test]
fn focus_over_floating_windows() {
    let (mut t, f) = tree(
        "
        h_tiles
        floating
        ├── window 1 [0 0 100 100]
        ├── window 2 [10 10 100 100] (focused)
        └── window 3 [20 20 100 100]
        ",
    );
    // Without geometry floating windows don't participate.
    assert_eq!(t.neighbor(f, Right, true), None);
    t.set_layout_context(SCREEN, &no_gaps(), 0.0);
    assert_eq!(t.neighbor(f, Right, true), Some(3));
    assert_eq!(t.neighbor(f, Left, true), Some(1));
    assert_eq!(t.neighbor(f, Right, false), None, "--ignore-floating");
}

#[test]
fn focus_from_tiling_to_floating_window_on_its_right() {
    let (t, _) = tree(
        "
        h_tiles
        ├── window 1 (focused)
        └── window 2
        floating
        └── window 9 [350 300 200 200]
        ",
    );
    // Floating center (450, 400) lies in window 1 (0..600), right of its center (300, 400):
    // it's seen as tiling right after 1.
    assert_eq!(
        t.neighbor_with_floating(1, Right, SCREEN, &no_gaps(), 0.0),
        Some(9)
    );
    assert_eq!(
        t.neighbor_with_floating(9, Right, SCREEN, &no_gaps(), 0.0),
        Some(2)
    );
    assert_eq!(
        t.neighbor_with_floating(9, Left, SCREEN, &no_gaps(), 0.0),
        Some(1)
    );
    // layout() records the context for neighbor()
    let _ = t.layout(SCREEN, &no_gaps(), 0.0);
    assert_eq!(t.neighbor(1, Right, true), Some(9));
    // and the tree itself is untouched
    assert_eq!(t.tiling_windows(), vec![1, 2]);
    assert_eq!(t.most_recent_window(), Some(1));
}

#[test]
fn focus_floating_window_left_of_center_is_inserted_before() {
    let (t, _) = tree(
        "h_tiles\n├── window 1 (focused)\n└── window 2\nfloating\n└── window 9 [100 300 200 200]",
    );
    assert_eq!(
        t.neighbor_with_floating(1, Left, SCREEN, &no_gaps(), 0.0),
        Some(9)
    );
    assert_eq!(
        t.neighbor_with_floating(1, Right, SCREEN, &no_gaps(), 0.0),
        Some(2)
    );
}

#[test]
fn focus_into_accordion_snaps_to_mru() {
    let (mut t, _) = tree(
        "
        h_tiles
        ├── window 1
        └── v_accordion
            ├── window 2
            ├── window 3
            └── window 4
        ",
    );
    t.mark_focused(3);
    t.mark_focused(1);
    assert_eq!(t.neighbor(1, Right, false), Some(3));
}

// ---------------------------------------------------------------- swap (SwapCommandTest.swift)

#[test]
fn swap_directional() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── v_tiles
        │   ├── window 1 (focused)
        │   └── window 2
        └── window 3
        ",
    );
    let target = t.neighbor(f, Right, false).unwrap();
    t.swap(f, target);
    assert_tree(
        &t,
        f,
        "h_tiles\n├── v_tiles\n│   ├── window 3\n│   └── window 2\n└── window 1 (focused)",
    );
    assert_eq!(t.most_recent_window(), Some(1));

    let target = t.neighbor(f, Left, false).unwrap();
    assert_eq!(target, 3);
    t.swap(f, target);
    assert_tree(
        &t,
        f,
        "h_tiles\n├── v_tiles\n│   ├── window 1 (focused)\n│   └── window 2\n└── window 3",
    );

    let target = t.neighbor(f, Down, false).unwrap();
    t.swap(f, target);
    assert_tree(
        &t,
        f,
        "h_tiles\n├── v_tiles\n│   ├── window 2\n│   └── window 1 (focused)\n└── window 3",
    );

    let target = t.neighbor(f, Up, false).unwrap();
    t.swap(f, target);
    assert_tree(
        &t,
        f,
        "h_tiles\n├── v_tiles\n│   ├── window 1 (focused)\n│   └── window 2\n└── window 3",
    );
    assert_eq!(t.most_recent_window(), Some(1));
}

#[test]
fn swap_dfs_relative() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── v_tiles
        │   ├── window 1 (focused)
        │   └── window 2
        └── window 3
        ",
    );
    let next = t.dfs_neighbor(f, true, false).unwrap();
    t.swap(f, next);
    assert_tree(
        &t,
        f,
        "h_tiles\n├── v_tiles\n│   ├── window 2\n│   └── window 1 (focused)\n└── window 3",
    );
    let next = t.dfs_neighbor(f, true, false).unwrap();
    t.swap(f, next);
    assert_tree(
        &t,
        f,
        "h_tiles\n├── v_tiles\n│   ├── window 2\n│   └── window 3\n└── window 1 (focused)",
    );
    assert_eq!(t.most_recent_window(), Some(1));
}

#[test]
fn swap_wrapping() {
    let (mut t, f) = tree("h_tiles\n├── window 1 (focused)\n├── window 2\n└── window 3");
    assert_eq!(t.neighbor(f, Left, false), None);
    let target = t.edge_window(Left.opposite()).unwrap();
    t.swap(f, target);
    assert_eq!(t.tiling_windows(), vec![3, 2, 1]);
    let target = t.edge_window(Right.opposite()).unwrap();
    t.swap(f, target);
    assert_eq!(t.tiling_windows(), vec![1, 2, 3]);

    let prev = t.dfs_neighbor(f, false, true).unwrap();
    t.swap(f, prev);
    assert_eq!(t.tiling_windows(), vec![3, 2, 1]);
}

#[test]
fn swap_keeps_slot_weights() {
    let mut t = from_root(cont(
        Tiles,
        Horizontal,
        1.0,
        vec![win(1, 100.0), win(2, 200.0), win(3, 300.0)],
    ));
    t.swap(1, 3);
    assert_eq!(t.tiling_windows(), vec![3, 2, 1]);
    assert_eq!(t.window_weight(3), Some(100.0));
    assert_eq!(t.window_weight(1), Some(300.0));
}

#[test]
fn swap_tiling_with_floating_keeps_each_kinds_slot() {
    let (mut t, _) =
        tree("h_tiles\n├── window 1\n└── window 2\nfloating\n└── window 3 [10 20 30 40]");
    t.swap(1, 3);
    assert_eq!(t.tiling_windows(), vec![3, 2]);
    assert_eq!(t.floating_windows(), vec![1]);
    assert_eq!(t.floating_frame(1), Some(r(10.0, 20.0, 30.0, 40.0)));
    assert_eq!(t.most_recent_window(), Some(1));
    t.swap(3, 1);
    assert_eq!(t.tiling_windows(), vec![1, 2]);
    assert_eq!(t.floating_windows(), vec![3]);
    assert_eq!(t.most_recent_window(), Some(3));
}

// ---------------------------------------------------------------- join-with (JoinWithCommandTest.swift)

#[test]
fn join_with_left_puts_window_last() {
    let (mut t, f) = tree("h_tiles\n├── window 1\n├── window 2 (focused)\n└── window 3");
    assert!(t.join_with(f, Left));
    assert_tree(
        &t,
        f,
        "h_tiles\n├── v_tiles\n│   ├── window 1\n│   └── window 2 (focused)\n└── window 3",
    );
}

#[test]
fn join_with_nothing_in_direction_fails() {
    let before = "h_tiles\n├── window 1 (focused)\n└── window 2";
    let (mut t, f) = tree(before);
    assert!(!t.join_with(f, Left));
    assert!(!t.join_with(f, Up));
    assert!(!t.join_with(42, Right));
    assert_tree(&t, f, before);
}

#[test]
fn join_with_container_keeps_its_weight_for_the_new_parent() {
    let mut t = from_root(cont(
        Tiles,
        Horizontal,
        1.0,
        vec![win(1, 100.0), win(2, 200.0), win(3, 300.0)],
    ));
    assert!(t.join_with(2, Right));
    let snap = t.to_snapshot();
    let SnapshotNode::Container { children, .. } = snap.root else {
        panic!()
    };
    assert_eq!(
        children[1],
        cont(Tiles, Vertical, 300.0, vec![win(2, 1.0), win(3, 1.0)]),
        "new container takes the joined node's slot and weight; children get auto weights"
    );
}

#[test]
fn join_with_climbs_to_parent_with_matching_orientation() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── v_tiles
        │   ├── window 1 (focused)
        │   └── window 2
        └── window 3
        ",
    );
    assert!(t.join_with(f, Right));
    t.normalize(NORM_ON);
    assert_tree(
        &t,
        f,
        "
        h_tiles
        ├── window 2
        └── v_tiles
            ├── window 1 (focused)
            └── window 3
        ",
    );
}

// ---------------------------------------------------------------- split (SplitCommandTest.swift)

#[test]
fn split_opposite_and_toggle() {
    let (mut t, f) = tree("h_tiles\n├── window 1 (focused)\n└── window 2");
    t.set_normalize_opts(NORM_OFF);
    assert!(t.split(f, Vertical, false));
    assert_tree(
        &t,
        f,
        "h_tiles\n├── v_tiles\n│   └── window 1 (focused)\n└── window 2",
    );
    // single child: orientation change only
    assert!(t.split(f, Horizontal, false));
    assert_tree(
        &t,
        f,
        "h_tiles\n├── h_tiles\n│   └── window 1 (focused)\n└── window 2",
    );
    assert!(!t.split(f, Horizontal, false), "already horizontal");
    assert!(!t.split(42, Horizontal, false));
}

#[test]
fn split_single_child_with_opposite_orientation_normalization_flips_ancestors() {
    let (mut t, f) = tree("h_tiles\n├── v_tiles\n│   └── window 1 (focused)\n└── window 2");
    t.set_normalize_opts(NORM_ON);
    assert!(t.split(f, Horizontal, false));
    assert_tree(
        &t,
        f,
        "v_tiles\n├── h_tiles\n│   └── window 1 (focused)\n└── window 2",
    );
}

// ---------------------------------------------------------------- layout (LayoutCommandTest.swift)

#[test]
fn layout_changes() {
    let (mut t, f) = tree("h_tiles\n├── window 1 (focused)\n└── window 2");
    t.set_container_layout(ContainerTarget::ParentOf(f), None, Some(Vertical));
    assert_eq!(t.root_layout(), (Tiles, Vertical));
    t.set_container_layout(ContainerTarget::ParentOf(f), Some(Accordion), None);
    assert_eq!(t.root_layout(), (Accordion, Vertical));
    t.set_container_layout(
        ContainerTarget::ParentOf(f),
        Some(Accordion),
        Some(Horizontal),
    );
    assert_tree(&t, f, "h_accordion\n├── window 1 (focused)\n└── window 2");
}

#[test]
fn layout_root_changes_root_instead_of_nested_parent() {
    let (mut t, f) = tree("h_tiles\n├── v_tiles\n│   └── window 1 (focused)\n└── window 2");
    t.set_normalize_opts(NORM_OFF);
    t.set_container_layout(ContainerTarget::Root, Some(Accordion), Some(Vertical));
    assert_tree(
        &t,
        f,
        "v_accordion\n├── v_tiles\n│   └── window 1 (focused)\n└── window 2",
    );
}

#[test]
fn layout_on_empty_workspace_and_floating_window() {
    let mut t = WorkspaceTree::new(Tiles, Horizontal);
    t.set_container_layout(ContainerTarget::Root, Some(Accordion), None);
    assert_eq!(t.root_layout(), (Accordion, Horizontal));
    t.insert_floating(1, r(0.0, 0.0, 1.0, 1.0));
    t.set_container_layout(ContainerTarget::ParentOf(1), Some(Tiles), Some(Vertical));
    assert_eq!(
        t.root_layout(),
        (Accordion, Horizontal),
        "floating windows have no tiling parent"
    );
}

#[test]
fn layout_orientation_change_flips_ancestors_with_normalization() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── window 1
        └── v_tiles
            ├── window 2 (focused)
            └── window 3
        ",
    );
    t.set_normalize_opts(NORM_ON);
    t.set_container_layout(ContainerTarget::ParentOf(f), None, Some(Horizontal));
    t.normalize(NORM_ON);
    assert_tree(
        &t,
        f,
        "v_tiles\n├── window 1\n└── h_tiles\n    ├── window 2 (focused)\n    └── window 3",
    );
}

#[test]
fn make_first_in_parent_keeps_weight_and_mru() {
    let mut t = from_root(cont(
        MasterStack,
        Horizontal,
        1.0,
        vec![win(1, 1.0), win(2, 5.0), win(3, 1.0)],
    ));
    t.mark_focused(1);
    t.make_first_in_parent(2);
    assert_eq!(t.tiling_windows(), vec![2, 1, 3]);
    assert_eq!(t.window_weight(2), Some(5.0));
    assert_eq!(t.most_recent_window(), Some(1));
}

// ---------------------------------------------------------------- resize (ResizeCommandTest.swift)

fn widths(t: &WorkspaceTree) -> Vec<f64> {
    t.layout(SCREEN, &no_gaps(), 0.0)
        .iter()
        .map(|(_, f)| f.width)
        .collect()
}

fn heights(t: &WorkspaceTree) -> Vec<f64> {
    t.layout(SCREEN, &no_gaps(), 0.0)
        .iter()
        .map(|(_, f)| f.height)
        .collect()
}

#[test]
fn resize_width_add_subtract_set() {
    let (mut t, _) = tree("h_tiles\n├── window 1\n├── window 2\n└── window 3");
    assert_eq!(widths(&t), vec![400.0, 400.0, 400.0]);
    assert!(t.try_resize(
        1,
        ResizeAxis::Width,
        ResizeBy::Add(200.0),
        SCREEN,
        &no_gaps()
    ));
    assert_eq!(widths(&t), vec![600.0, 300.0, 300.0]);
    assert!(t.try_resize(
        1,
        ResizeAxis::Width,
        ResizeBy::Subtract(300.0),
        SCREEN,
        &no_gaps()
    ));
    assert_eq!(widths(&t), vec![300.0, 450.0, 450.0]);
    t.resize(
        2,
        ResizeAxis::Width,
        ResizeBy::Set(250.0),
        SCREEN,
        &no_gaps(),
    );
    assert_eq!(widths(&t), vec![400.0, 250.0, 550.0]);
}

#[test]
fn resize_set_is_the_slot_size_including_half_gaps() {
    let (mut t, _) = tree("h_tiles\n├── window 1\n└── window 2");
    let g = gaps(10.0, 0.0);
    t.resize(1, ResizeAxis::Width, ResizeBy::Set(800.0), SCREEN, &g);
    let frames = t.layout(SCREEN, &g, 0.0);
    assert_eq!(frames[0].1, r(0.0, 0.0, 795.0, 800.0));
    assert_eq!(frames[1].1, r(805.0, 0.0, 395.0, 800.0));
}

#[test]
fn resize_height_climbs_to_vertical_ancestor() {
    let (mut t, _) = tree("h_tiles\n├── window 0\n└── v_tiles\n    ├── window 1\n    └── window 2");
    assert!(t.try_resize(
        1,
        ResizeAxis::Height,
        ResizeBy::Add(200.0),
        SCREEN,
        &no_gaps()
    ));
    assert_eq!(heights(&t), vec![800.0, 600.0, 200.0]);
    assert_eq!(widths(&t), vec![600.0, 600.0, 600.0]);
}

#[test]
fn resize_smart_uses_immediate_parent() {
    let (mut t, _) = tree("h_tiles\n├── v_tiles\n│   ├── window 1\n│   └── window 2\n└── window 3");
    assert!(t.try_resize(
        1,
        ResizeAxis::Smart,
        ResizeBy::Add(200.0),
        SCREEN,
        &no_gaps()
    ));
    assert_eq!(heights(&t), vec![600.0, 200.0, 800.0]);
    assert_eq!(
        widths(&t),
        vec![600.0, 600.0, 600.0],
        "horizontal sibling untouched"
    );
}

#[test]
fn resize_smart_opposite_resizes_ancestor_container() {
    let (mut t, _) = tree("h_tiles\n├── v_tiles\n│   ├── window 1\n│   └── window 2\n└── window 3");
    assert!(t.try_resize(
        1,
        ResizeAxis::SmartOpposite,
        ResizeBy::Add(200.0),
        SCREEN,
        &no_gaps()
    ));
    assert_eq!(widths(&t), vec![800.0, 800.0, 400.0]);
    assert_eq!(heights(&t), vec![400.0, 400.0, 800.0]);
}

#[test]
fn resize_failures() {
    let (mut t, _) =
        tree("h_tiles\n├── window 1\n└── window 2\nfloating\n└── window 3 [0 0 10 10]");
    assert!(
        !t.try_resize(
            1,
            ResizeAxis::Height,
            ResizeBy::Add(2.0),
            SCREEN,
            &no_gaps()
        ),
        "no vertical ancestor"
    );
    assert!(
        !t.try_resize(3, ResizeAxis::Width, ResizeBy::Add(2.0), SCREEN, &no_gaps()),
        "floating"
    );
    let (mut single, _) = tree("h_tiles\n└── window 1");
    assert!(
        !single.try_resize(1, ResizeAxis::Width, ResizeBy::Add(2.0), SCREEN, &no_gaps()),
        "single child"
    );
    let (mut acc, _) = tree("h_accordion\n├── window 1\n└── window 2");
    assert!(
        !acc.try_resize(1, ResizeAxis::Smart, ResizeBy::Add(2.0), SCREEN, &no_gaps()),
        "accordion"
    );
}

#[test]
fn resize_survives_monitor_size_change() {
    let (mut t, _) = tree("h_tiles\n├── window 1\n└── window 2");
    t.resize(
        1,
        ResizeAxis::Width,
        ResizeBy::Add(200.0),
        SCREEN,
        &no_gaps(),
    );
    assert_eq!(widths(&t), vec![800.0, 400.0]);
    // AeroSpace distributes the extra width additively
    let wide = r(0.0, 0.0, 2000.0, 800.0);
    let frames = t.layout(wide, &no_gaps(), 0.0);
    assert_eq!(frames[0].1.width, 1200.0);
    assert_eq!(frames[1].1.width, 800.0);
}

// ---------------------------------------------------------------- resize with mouse

#[test]
fn resize_to_frame_moves_shared_edge() {
    let (mut t, _) = tree("h_tiles\n├── window 1\n├── window 2\n└── window 3");
    // drag window 1's right edge from 400 to 500
    t.resize_to_frame(1, r(0.0, 0.0, 500.0, 800.0), SCREEN, &no_gaps());
    assert_eq!(widths(&t), vec![500.0, 350.0, 350.0]);
    // idempotent
    t.resize_to_frame(1, r(0.0, 0.0, 500.0, 800.0), SCREEN, &no_gaps());
    assert_eq!(widths(&t), vec![500.0, 350.0, 350.0]);
}

#[test]
fn resize_to_frame_left_edge_and_nested() {
    let (mut t, _) = tree("h_tiles\n├── window 1\n└── v_tiles\n    ├── window 2\n    └── window 3");
    // window 2 at (600,0,600,400): drag its left edge to 500 and bottom edge to 500
    t.resize_to_frame(2, r(500.0, 0.0, 700.0, 500.0), SCREEN, &no_gaps());
    let frames = t.layout(SCREEN, &no_gaps(), 0.0);
    assert_eq!(frames[0].1, r(0.0, 0.0, 500.0, 800.0));
    assert_eq!(frames[1].1, r(500.0, 0.0, 700.0, 500.0));
    assert_eq!(frames[2].1, r(500.0, 500.0, 700.0, 300.0));
}

#[test]
fn resize_to_frame_ignores_small_drift() {
    let (mut t, _) = tree("h_tiles\n├── window 1\n└── window 2");
    t.resize_to_frame(1, r(0.0, 0.0, 604.0, 800.0), SCREEN, &no_gaps());
    assert_eq!(widths(&t), vec![600.0, 600.0]);
}

// ---------------------------------------------------------------- balance / flatten / normalize

#[test]
fn balance_resets_tiles_weights_recursively() {
    let mut t = from_root(cont(
        Tiles,
        Horizontal,
        1.0,
        vec![
            win(1, 1.0),
            win(2, 2.0),
            cont(Accordion, Vertical, 3.0, vec![win(3, 7.0), win(4, 9.0)]),
        ],
    ));
    t.balance();
    let snap = t.to_snapshot();
    assert_eq!(
        snap.root,
        cont(
            Tiles,
            Horizontal,
            1.0,
            vec![
                win(1, 1.0),
                win(2, 1.0),
                cont(Accordion, Vertical, 1.0, vec![win(3, 7.0), win(4, 9.0)])
            ]
        ),
        "accordion children keep their weights"
    );
}

#[test]
fn flatten_keeps_floating_windows() {
    let (mut t, _) = tree(
        "
        h_tiles
        ├── window 1
        └── h_tiles
            └── window 2
        floating
        └── window 3 [0 0 10 10]
        ",
    );
    t.flatten();
    t.normalize(NORM_OFF);
    assert_dump(
        &t,
        "h_tiles\n├── window 1\n└── window 2\nfloating\n└── window 3 [0 0 10 10]",
    );
    assert_eq!(t.window_weight(1), Some(1.0));
}

#[test]
fn normalize_does_not_remove_root() {
    let mut t = WorkspaceTree::new(Tiles, Horizontal);
    t.normalize(NORM_OFF);
    t.normalize(NORM_ON);
    assert_eq!(t.dump(), "h_tiles");
}

#[test]
fn normalize_single_window_child() {
    let (mut t, _) = tree("h_tiles\n├── window 0\n└── h_tiles\n    └── window 1");
    t.normalize(NORM_ON);
    assert_dump(&t, "h_tiles\n├── window 0\n└── window 1");
}

#[test]
fn normalize_removes_effectively_empty_containers() {
    let mut t = from_root(cont(
        Tiles,
        Horizontal,
        1.0,
        vec![cont(Tiles, Vertical, 1.0, vec![win(1, 1.0)])],
    ));
    t.remove(1);
    t.insert_floating(1, r(0.0, 0.0, 1.0, 1.0));
    t.normalize(NORM_OFF);
    assert_dump(&t, "h_tiles\nfloating\n└── window 1 [0 0 1 1]");
}

#[test]
fn normalize_flatten_containers_toggle() {
    let mut t = from_root(cont(
        Tiles,
        Horizontal,
        1.0,
        vec![cont(Tiles, Vertical, 1.0, vec![win(1, 1.0)])],
    ));
    t.normalize(NORM_OFF);
    assert_dump(&t, "h_tiles\n└── v_tiles\n    └── window 1");
    t.normalize(NormalizeOpts {
        flatten_containers: true,
        opposite_orientation_for_nested_containers: false,
    });
    // AeroSpace: the root's only child is a container, so that container becomes the root
    assert_dump(&t, "v_tiles\n└── window 1");
}

#[test]
fn normalize_root_with_single_container_child_is_replaced() {
    let (mut t, _) = tree("h_accordion\n└── v_tiles\n    ├── window 1\n    └── window 2");
    t.normalize(NORM_ON);
    assert_dump(&t, "v_tiles\n├── window 1\n└── window 2");
}

#[test]
fn normalize_keeps_master_stack_root() {
    let (mut t, _) = tree("h_master_stack\n└── v_tiles\n    ├── window 1\n    └── window 2");
    t.normalize(NORM_ON);
    assert_dump(
        &t,
        "h_master_stack\n└── v_tiles\n    ├── window 1\n    └── window 2",
    );
    let (mut t, _) = tree("h_master_stack\n└── window 1");
    t.normalize(NORM_ON);
    assert_dump(&t, "h_master_stack\n└── window 1");
}

#[test]
fn normalize_opposite_orientation() {
    let (mut t, _) = tree(
        "
        h_tiles
        ├── window 1
        └── h_tiles
            ├── window 2
            └── h_accordion
                ├── window 3
                └── window 4
        ",
    );
    t.normalize(NORM_ON);
    assert_dump(
        &t,
        "
        h_tiles
        ├── window 1
        └── v_tiles
            ├── window 2
            └── h_accordion
                ├── window 3
                └── window 4
        ",
    );
}

#[test]
fn normalize_flatten_keeps_weight_of_the_replaced_container() {
    let mut t = from_root(cont(
        Tiles,
        Horizontal,
        1.0,
        vec![
            win(1, 100.0),
            cont(Tiles, Vertical, 300.0, vec![win(2, 5.0)]),
        ],
    ));
    t.normalize(NORM_ON);
    assert_eq!(t.window_weight(2), Some(300.0));
}

// ---------------------------------------------------------------- fullscreen

#[test]
fn fullscreen_covers_rect_and_exits_on_focus_change() {
    let (mut t, _) =
        tree("h_tiles\n├── window 1\n└── window 2\nfloating\n└── window 3 [5 5 50 50]");
    let g = gaps(10.0, 20.0);
    t.set_fullscreen(Some(1), false);
    assert_eq!(t.fullscreen_window(), Some(1));
    assert_eq!(
        frame_of(&t, 1, SCREEN, &g, 0.0),
        r(20.0, 20.0, 1160.0, 760.0)
    );
    assert_eq!(
        frame_of(&t, 2, SCREEN, &g, 0.0),
        r(605.0, 20.0, 575.0, 760.0),
        "others keep their frames"
    );

    t.set_fullscreen(Some(1), true);
    assert!(t.fullscreen_no_outer_gaps());
    assert_eq!(frame_of(&t, 1, SCREEN, &g, 0.0), SCREEN);

    t.mark_focused(3); // floating focus doesn't exit fullscreen
    assert_eq!(t.fullscreen_window(), Some(1));
    t.mark_focused(2);
    assert_eq!(t.fullscreen_window(), None);
    assert_eq!(
        frame_of(&t, 1, SCREEN, &g, 0.0),
        r(20.0, 20.0, 575.0, 760.0)
    );
}

#[test]
fn fullscreen_ends_when_window_removed_or_new_window_appears() {
    let (mut t, _) = tree("h_tiles\n├── window 1\n└── window 2");
    t.set_fullscreen(Some(2), false);
    t.insert_tiling(3, InsertPosition::After(2));
    assert_eq!(t.fullscreen_window(), None);

    t.set_fullscreen(Some(2), false);
    t.remove(2);
    assert_eq!(t.fullscreen_window(), None);

    t.set_fullscreen(Some(42), false);
    assert_eq!(t.fullscreen_window(), None);
    t.set_fullscreen(Some(1), false);
    t.set_fullscreen(None, false);
    assert_eq!(t.fullscreen_window(), None);
}

#[test]
fn floating_fullscreen_window() {
    let (mut t, _) = tree("h_tiles\n└── window 1\nfloating\n└── window 2 [5 5 50 50]");
    t.set_fullscreen(Some(2), false);
    assert_eq!(
        frame_of(&t, 2, SCREEN, &gaps(0.0, 8.0), 0.0),
        r(8.0, 8.0, 1184.0, 784.0)
    );
    t.mark_focused(1);
    assert_eq!(t.fullscreen_window(), Some(2));
}

// ---------------------------------------------------------------- mouse drop target

#[test]
fn tiling_window_at_point() {
    let (t, _) = tree("h_tiles\n├── window 1\n└── v_tiles\n    ├── window 2\n    └── window 3");
    let g = gaps(10.0, 0.0);
    assert_eq!(
        t.tiling_window_at(Point { x: 10.0, y: 10.0 }, SCREEN, &g, 0.0),
        Some(1)
    );
    assert_eq!(
        t.tiling_window_at(Point { x: 900.0, y: 100.0 }, SCREEN, &g, 0.0),
        Some(2)
    );
    assert_eq!(
        t.tiling_window_at(Point { x: 900.0, y: 700.0 }, SCREEN, &g, 0.0),
        Some(3)
    );
    assert_eq!(
        t.tiling_window_at(Point { x: 600.0, y: 100.0 }, SCREEN, &g, 0.0),
        None,
        "in the gap"
    );
    assert_eq!(
        t.tiling_window_at(
            Point {
                x: 5000.0,
                y: 100.0
            },
            SCREEN,
            &g,
            0.0
        ),
        None
    );
}

#[test]
fn tiling_window_at_in_accordion_is_the_mru_child() {
    let (mut t, _) = tree("h_accordion\n├── window 1\n├── window 2\n└── window 3");
    t.mark_focused(2);
    assert_eq!(
        t.tiling_window_at(Point { x: 10.0, y: 10.0 }, SCREEN, &no_gaps(), 30.0),
        Some(2)
    );
}

// ---------------------------------------------------------------- snapshots & dump

#[test]
fn snapshot_round_trip_and_pruning() {
    let snap = TreeSnapshot {
        root: cont(
            Tiles,
            Horizontal,
            1.0,
            vec![
                win(1, 250.0),
                cont(
                    Accordion,
                    Vertical,
                    750.0,
                    vec![win(2, 1.0), cont(Tiles, Horizontal, 2.0, vec![win(3, 1.0)])],
                ),
                cont(Tiles, Vertical, 3.0, vec![win(4, 1.5), win(5, 2.5)]),
            ],
        ),
        floating: vec![(6, r(1.5, 2.0, 300.0, 200.0)), (7, r(0.0, 0.0, 10.0, 10.0))],
        fullscreen: Some((4, true)),
    };
    let t = WorkspaceTree::from_snapshot(&snap, &|_| true);
    assert_eq!(t.to_snapshot(), snap);
    assert_eq!(t.fullscreen_window(), Some(4));

    let pruned = WorkspaceTree::from_snapshot(&snap, &|w| ![3, 4, 5, 7].contains(&w));
    assert_dump(
        &pruned,
        "
        h_tiles
        ├── window 1
        └── v_accordion
            └── window 2
        floating
        └── window 6 [1.5 2 300 200]
        ",
    );
    assert_eq!(pruned.fullscreen_window(), None);
    assert_eq!(pruned.window_weight(2), Some(1.0));
}

#[test]
fn snapshot_drops_duplicates_and_wraps_window_root() {
    let snap = TreeSnapshot {
        root: cont(Tiles, Horizontal, 1.0, vec![win(1, 1.0), win(1, 1.0)]),
        floating: vec![(1, r(0.0, 0.0, 1.0, 1.0)), (2, r(0.0, 0.0, 1.0, 1.0))],
        fullscreen: None,
    };
    let t = WorkspaceTree::from_snapshot(&snap, &|_| true);
    assert_eq!(t.all_windows(), vec![1, 2]);
    let odd = TreeSnapshot {
        root: win(9, 1.0),
        floating: vec![],
        fullscreen: None,
    };
    assert_dump(
        &WorkspaceTree::from_snapshot(&odd, &|_| true),
        "h_tiles\n└── window 9",
    );
}

#[test]
fn dump_markers_and_parse_round_trip() {
    let text = dedent(
        "
        v_master_stack
        ├── window 1 (focused)
        └── h_accordion
            ├── window 2 (fullscreen, no-outer-gaps)
            └── window 3
        floating
        └── window 4 [1 2 3 4]
        ",
    );
    let (t, focused) = WorkspaceTree::from_dump(&text).unwrap();
    assert_eq!(focused, Some(1));
    assert_eq!(t.dump_with_focus(focused), text);
    assert_eq!(
        WorkspaceTree::from_dump(&t.dump()).unwrap().0.dump(),
        t.dump()
    );
}

#[test]
fn from_dump_rejects_garbage() {
    assert!(WorkspaceTree::from_dump("").is_err());
    assert!(WorkspaceTree::from_dump("x_tiles").is_err());
    assert!(WorkspaceTree::from_dump("h_tiles\n├── window x").is_err());
    assert!(WorkspaceTree::from_dump("h_tiles\n├── window 1\n└── window 1").is_err());
    assert!(WorkspaceTree::from_dump("h_tiles\n        └── window 1").is_err());
}

#[test]
fn default_insert_position_follows_aerospace_new_window_placement() {
    let mut t = WorkspaceTree::new(Tiles, Horizontal);
    assert_eq!(t.default_insert_position(), InsertPosition::AppendToRoot);
    t.insert_tiling(1, t.default_insert_position());
    t.insert_tiling(2, t.default_insert_position());
    t.mark_focused(1);
    t.insert_tiling(3, t.default_insert_position());
    assert_eq!(t.tiling_windows(), vec![1, 3, 2]);
    t.insert_floating(4, r(0.0, 0.0, 1.0, 1.0));
    assert_eq!(
        t.default_insert_position(),
        InsertPosition::AppendToRoot,
        "floating window is most recent"
    );
}
