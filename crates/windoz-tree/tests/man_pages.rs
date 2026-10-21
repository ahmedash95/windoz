//! Every tree example from the AeroSpace 0.21.3 man pages, as exact before/after dumps.
//! The man pages describe the default config, so results are also checked to be stable under
//! the default normalization.

mod common;

use common::*;
use windoz_tree::{MoveOutcome, NormalizeOpts};
use windoz_types::{Direction, Orientation};

fn check_normalized_stable(t: &mut windoz_tree::WorkspaceTree, focused: u32, expected: &str) {
    t.normalize(NormalizeOpts::default());
    assert_tree(t, focused, expected);
}

#[test]
fn move_example_1_swap_with_sibling() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── window 1 (focused)
        └── window 2
        ",
    );
    assert_eq!(t.move_window(f, Direction::Right, true), MoveOutcome::Moved);
    let expected = "
        h_tiles
        ├── window 2
        └── window 1 (focused)
        ";
    assert_tree(&t, f, expected);
    check_normalized_stable(&mut t, f, expected);
}

#[test]
fn move_example_2_move_into_container() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── window 1
        ├── window 2 (focused)
        └── v_tiles
            ├── window 3
            └── window 4
        ",
    );
    assert_eq!(t.move_window(f, Direction::Right, true), MoveOutcome::Moved);
    let expected = "
        h_tiles
        ├── window 1
        └── v_tiles
            ├── window 3
            ├── window 2 (focused)
            └── window 4
        ";
    assert_tree(&t, f, expected);
    check_normalized_stable(&mut t, f, expected);
}

#[test]
fn move_example_3_move_out_of_container() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── window 1
        └── v_tiles
            ├── window 3
            ├── window 2 (focused)
            └── window 4
        ",
    );
    assert_eq!(t.move_window(f, Direction::Left, true), MoveOutcome::Moved);
    let expected = "
        h_tiles
        ├── window 1
        ├── window 2 (focused)
        └── v_tiles
            ├── window 3
            └── window 4
        ";
    assert_tree(&t, f, expected);
    check_normalized_stable(&mut t, f, expected);
}

#[test]
fn move_example_4_implicit_container() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── window 1
        ├── window 2 (focused)
        └── window 3
        ",
    );
    assert_eq!(t.move_window(f, Direction::Up, true), MoveOutcome::Moved);
    let expected = "
        v_tiles
        ├── window 2 (focused)
        └── h_tiles
            ├── window 1
            └── window 3
        ";
    assert_tree(&t, f, expected);
    check_normalized_stable(&mut t, f, expected);
}

#[test]
fn move_example_4_without_implicit_container_reports_boundary() {
    let before = "
        h_tiles
        ├── window 1
        ├── window 2 (focused)
        └── window 3
        ";
    let (mut t, f) = tree(before);
    assert_eq!(
        t.move_window(f, Direction::Up, false),
        MoveOutcome::AtBoundary
    );
    assert_tree(&t, f, before);
}

#[test]
fn join_with_example() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── window 1
        ├── window 2 (focused)
        └── window 3
        ",
    );
    assert!(t.join_with(f, Direction::Right));
    let expected = "
        h_tiles
        ├── window 1
        └── v_tiles
            ├── window 2 (focused)
            └── window 3
        ";
    assert_tree(&t, f, expected);
    check_normalized_stable(&mut t, f, expected);
}

#[test]
fn split_man_page_creates_container_when_parent_has_siblings() {
    // "If the parent of focused window contains more than one child, then the command creates
    // a new tiling container, replaces the focused window with it, puts the window inside."
    let (mut t, f) = tree(
        "
        h_tiles
        ├── window 1 (focused)
        └── window 2
        ",
    );
    assert!(t.split(f, Orientation::Vertical, false));
    assert_tree(
        &t,
        f,
        "
        h_tiles
        ├── v_tiles
        │   └── window 1 (focused)
        └── window 2
        ",
    );
}

#[test]
fn split_man_page_changes_orientation_of_single_child_parent() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── v_tiles
        │   └── window 1 (focused)
        └── window 2
        ",
    );
    t.set_normalize_opts(NORM_OFF);
    assert!(t.split(f, Orientation::Horizontal, false));
    assert_tree(
        &t,
        f,
        "
        h_tiles
        ├── h_tiles
        │   └── window 1 (focused)
        └── window 2
        ",
    );
}

#[test]
fn split_man_page_has_no_effect_with_flatten_normalization() {
    let before = "
        h_tiles
        ├── window 1 (focused)
        └── window 2
        ";
    let (mut t, f) = tree(before);
    assert!(!t.split(f, Orientation::Vertical, true));
    assert_tree(&t, f, before);
}

#[test]
fn flatten_workspace_tree_resets_the_tree() {
    let (mut t, f) = tree(
        "
        h_tiles
        ├── window 1
        └── v_tiles
            ├── window 2 (focused)
            └── h_tiles
                ├── window 3
                └── window 4
        ",
    );
    t.flatten();
    t.normalize(NormalizeOpts::default());
    assert_tree(
        &t,
        f,
        "
        h_tiles
        ├── window 1
        ├── window 2 (focused)
        ├── window 3
        └── window 4
        ",
    );
}
