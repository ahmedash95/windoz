//! Layout engine: exact frames for the important cases, insta snapshots for the rest.

mod common;

use common::*;
use insta::assert_snapshot;
use windoz_tree::{LayoutGaps, MasterStackOpts, WorkspaceTree};
use windoz_types::Rect;

fn odd_rect() -> Rect {
    r(13.5, 25.0, 1001.0, 777.0)
}

fn odd_gaps() -> LayoutGaps {
    LayoutGaps {
        inner_horizontal: 7.0,
        inner_vertical: 5.0,
        outer_left: 5.0,
        outer_right: 3.0,
        outer_top: 2.5,
        outer_bottom: 9.0,
    }
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x < b.max_x() && b.x < a.max_x() && a.y < b.max_y() && b.y < a.max_y()
}

/// With zero gaps, tiles-only trees must cover the rect exactly: no overlap, no hole, and every
/// coordinate a whole number.
fn assert_exact_cover(t: &WorkspaceTree, rect: Rect) {
    let frames = t.layout(rect, &no_gaps(), 0.0);
    let area: f64 = frames.iter().map(|(_, f)| f.width * f.height).sum();
    let rr = Rect::new(
        rect.x.round(),
        rect.y.round(),
        (rect.max_x()).round() - rect.x.round(),
        rect.max_y().round() - rect.y.round(),
    );
    assert_eq!(area, rr.width * rr.height, "{}", fmt_frames(&frames));
    for (i, (_, a)) in frames.iter().enumerate() {
        for v in [a.x, a.y, a.width, a.height] {
            assert_eq!(v, v.round(), "non-integral frame {a:?}");
        }
        assert!(a.x >= rr.x && a.y >= rr.y && a.max_x() <= rr.max_x() && a.max_y() <= rr.max_y());
        for (_, b) in &frames[i + 1..] {
            assert!(!overlap(a, b), "{a:?} overlaps {b:?}");
        }
    }
}

// ---------------------------------------------------------------- tiles

#[test]
fn tiles_split_evenly_without_gaps() {
    let t = tree_nf("h_tiles\n├── window 1\n├── window 2\n└── window 3");
    let frames = t.layout(SCREEN, &no_gaps(), 0.0);
    assert_eq!(
        frames,
        vec![
            (1, r(0.0, 0.0, 400.0, 800.0)),
            (2, r(400.0, 0.0, 400.0, 800.0)),
            (3, r(800.0, 0.0, 400.0, 800.0))
        ]
    );
}

#[test]
fn tiles_with_inner_and_outer_gaps() {
    let t = tree_nf("h_tiles\n├── window 1\n├── window 2\n└── window 3");
    let frames = t.layout(SCREEN, &gaps(10.0, 10.0), 0.0);
    // 1180 wide, three 393.33 slots, half a gap carved from each side of inner boundaries
    assert_eq!(
        frames,
        vec![
            (1, r(10.0, 10.0, 388.0, 780.0)),
            (2, r(408.0, 10.0, 384.0, 780.0)),
            (3, r(802.0, 10.0, 388.0, 780.0))
        ]
    );
    for w in frames.windows(2) {
        assert_eq!(w[1].1.x - w[0].1.max_x(), 10.0, "exact inner gap");
    }
}

#[test]
fn vertical_gap_between_stacked_windows() {
    let t = tree_nf("v_tiles\n├── window 1\n└── window 2");
    let g = LayoutGaps {
        inner_horizontal: 30.0,
        inner_vertical: 6.0,
        ..Default::default()
    };
    let frames = t.layout(SCREEN, &g, 0.0);
    assert_eq!(
        frames,
        vec![
            (1, r(0.0, 0.0, 1200.0, 397.0)),
            (2, r(0.0, 403.0, 1200.0, 397.0))
        ]
    );
}

#[test]
fn snapshot_tiles_gaps_0() {
    let t = tree_nf("h_tiles\n├── window 1\n├── window 2\n└── window 3");
    assert_snapshot!(layout_report(&t, SCREEN, &no_gaps(), 0.0));
}

#[test]
fn snapshot_tiles_gaps_10() {
    let t = tree_nf("h_tiles\n├── window 1\n├── window 2\n└── window 3");
    assert_snapshot!(layout_report(&t, SCREEN, &gaps(10.0, 10.0), 0.0));
}

#[test]
fn single_window_fills_rect_minus_outer_gaps() {
    let t = tree_nf("h_tiles\n└── window 1");
    assert_eq!(
        frame_of(&t, 1, SCREEN, &gaps(10.0, 16.0), 0.0),
        r(16.0, 16.0, 1168.0, 768.0)
    );
}

#[test]
fn empty_workspace_lays_out_nothing() {
    let t = tree_nf("h_tiles");
    assert!(t.layout(SCREEN, &no_gaps(), 0.0).is_empty());
}

// ---------------------------------------------------------------- nested

const NESTED: &str = "
    h_tiles
    ├── window 1
    ├── v_tiles
    │   ├── window 2
    │   └── h_tiles
    │       ├── window 3
    │       └── window 4
    └── window 5
    ";

#[test]
fn nested_exact_cover() {
    assert_exact_cover(&tree_nf(NESTED), SCREEN);
    assert_exact_cover(&tree_nf(NESTED), odd_rect());
}

#[test]
fn snapshot_nested_gaps_0() {
    assert_snapshot!(layout_report(&tree_nf(NESTED), SCREEN, &no_gaps(), 0.0));
}

#[test]
fn snapshot_nested_gaps_10() {
    assert_snapshot!(layout_report(
        &tree_nf(NESTED),
        SCREEN,
        &gaps(10.0, 10.0),
        0.0
    ));
}

// ---------------------------------------------------------------- odd sizes

#[test]
fn odd_sizes_share_edges_exactly() {
    let t = tree_nf("h_tiles\n├── window 1\n├── window 2\n├── window 3\n├── window 4\n├── window 5\n├── window 6\n└── window 7");
    let rect = r(0.0, 0.0, 1000.0, 333.0);
    let frames = t.layout(rect, &no_gaps(), 0.0);
    for w in frames.windows(2) {
        assert_eq!(w[0].1.max_x(), w[1].1.x, "shared edge");
    }
    assert_eq!(frames.last().unwrap().1.max_x(), 1000.0);
    assert_exact_cover(&t, rect);
    assert_exact_cover(&t, odd_rect());
}

#[test]
fn snapshot_odd_sizes() {
    let t = tree_nf(NESTED);
    assert_snapshot!(layout_report(&t, odd_rect(), &odd_gaps(), 0.0));
}

#[test]
fn snapshot_odd_weights() {
    let mut t = tree_nf("h_tiles\n├── window 1\n├── window 2\n└── window 3");
    t.resize(
        1,
        windoz_tree::ResizeAxis::Width,
        windoz_tree::ResizeBy::Add(123.4),
        odd_rect(),
        &odd_gaps(),
    );
    assert_snapshot!(layout_report(&t, odd_rect(), &odd_gaps(), 0.0));
}

// ---------------------------------------------------------------- accordion

const ACCORDION: &str = "
    h_accordion
    ├── window 1
    ├── window 2
    ├── window 3
    ├── window 4
    └── window 5
    ";

#[test]
fn accordion_padding_0_is_every_window_full_size() {
    let mut t = tree_nf(ACCORDION);
    t.mark_focused(3);
    for (_, f) in t.layout(SCREEN, &gaps(10.0, 10.0), 0.0) {
        assert_eq!(f, r(10.0, 10.0, 1180.0, 780.0));
    }
}

#[test]
fn accordion_padding_30_follows_aerospace() {
    let mut t = tree_nf(ACCORDION);
    t.mark_focused(3);
    let frames = t.layout(SCREEN, &no_gaps(), 30.0);
    // index 0: (0, p); mru-1: (0, 2p); mru: (p, p); mru+1: (2p, 0); last: (p, 0)
    assert_eq!(
        frames,
        vec![
            (1, r(0.0, 0.0, 1170.0, 800.0)),
            (2, r(0.0, 0.0, 1140.0, 800.0)),
            (3, r(30.0, 0.0, 1140.0, 800.0)),
            (4, r(60.0, 0.0, 1140.0, 800.0)),
            (5, r(30.0, 0.0, 1170.0, 800.0)),
        ]
    );
}

#[test]
fn accordion_single_child_has_no_padding() {
    let t = tree_nf("v_accordion\n└── window 1");
    assert_eq!(frame_of(&t, 1, SCREEN, &no_gaps(), 30.0), SCREEN);
}

#[test]
fn snapshot_accordion_padding_0() {
    let mut t = tree_nf(ACCORDION);
    t.mark_focused(3);
    assert_snapshot!(layout_report(&t, SCREEN, &no_gaps(), 0.0));
}

#[test]
fn snapshot_accordion_padding_30() {
    let mut t = tree_nf(ACCORDION);
    t.mark_focused(4);
    assert_snapshot!(layout_report(&t, SCREEN, &gaps(10.0, 10.0), 30.0));
}

#[test]
fn snapshot_vertical_accordion_with_nested_tiles() {
    let mut t = tree_nf(
        "v_accordion\n├── window 1\n├── h_tiles\n│   ├── window 2\n│   └── window 3\n└── window 4",
    );
    t.mark_focused(2);
    assert_snapshot!(layout_report(&t, SCREEN, &gaps(10.0, 0.0), 30.0));
}

// ---------------------------------------------------------------- master-stack

fn ms(n: u32) -> WorkspaceTree {
    let mut s = String::from("h_master_stack");
    for i in 1..=n {
        s.push_str(&format!(
            "\n{} window {i}",
            if i == n { "└──" } else { "├──" }
        ));
    }
    tree_nf(&s)
}

#[test]
fn master_stack_single_window_keeps_main_size() {
    let t = ms(1);
    assert_eq!(
        frame_of(&t, 1, SCREEN, &no_gaps(), 0.0),
        r(0.0, 0.0, 720.0, 800.0)
    );
    let mut t = ms(1);
    t.set_master_stack_opts(MasterStackOpts {
        main_ratio: 0.6,
        keep_main_size_when_alone: false,
    });
    assert_eq!(frame_of(&t, 1, SCREEN, &no_gaps(), 0.0), SCREEN);
}

#[test]
fn master_stack_main_does_not_move_when_stack_appears() {
    let g = gaps(10.0, 10.0);
    let alone = frame_of(&ms(1), 1, SCREEN, &g, 0.0);
    let with_stack = frame_of(&ms(2), 1, SCREEN, &g, 0.0);
    assert_eq!(alone, with_stack);
}

#[test]
fn master_stack_four_windows() {
    let frames = ms(4).layout(SCREEN, &no_gaps(), 0.0);
    assert_eq!(
        frames,
        vec![
            (1, r(0.0, 0.0, 720.0, 800.0)),
            (2, r(720.0, 0.0, 480.0, 267.0)),
            (3, r(720.0, 267.0, 480.0, 266.0)),
            (4, r(720.0, 533.0, 480.0, 267.0)),
        ]
    );
    assert_exact_cover(&ms(4), odd_rect());
}

#[test]
fn snapshot_master_stack_1() {
    assert_snapshot!(layout_report(&ms(1), SCREEN, &gaps(10.0, 10.0), 0.0));
}

#[test]
fn snapshot_master_stack_2() {
    assert_snapshot!(layout_report(&ms(2), SCREEN, &gaps(10.0, 10.0), 0.0));
}

#[test]
fn snapshot_master_stack_4() {
    assert_snapshot!(layout_report(&ms(4), SCREEN, &gaps(10.0, 10.0), 0.0));
}

#[test]
fn snapshot_master_stack_4_gaps_0() {
    assert_snapshot!(layout_report(&ms(4), SCREEN, &no_gaps(), 0.0));
}

#[test]
fn snapshot_master_stack_vertical_custom_ratio() {
    let mut t = tree_nf("v_master_stack\n├── window 1\n├── window 2\n└── window 3");
    t.set_master_stack_opts(MasterStackOpts {
        main_ratio: 0.5,
        keep_main_size_when_alone: true,
    });
    assert_snapshot!(layout_report(&t, odd_rect(), &odd_gaps(), 0.0));
}

#[test]
fn master_stack_navigation() {
    let mut t = ms(4);
    use windoz_types::Direction::*;
    assert_eq!(t.neighbor(1, Right, false), Some(2));
    t.mark_focused(3);
    assert_eq!(t.neighbor(1, Right, false), Some(2), "main -> top of stack");
    assert_eq!(t.neighbor(3, Left, false), Some(1));
    assert_eq!(t.neighbor(3, Up, false), Some(2));
    assert_eq!(t.neighbor(3, Down, false), Some(4));
    assert_eq!(t.neighbor(2, Up, false), None);
    assert_eq!(t.neighbor(1, Down, false), None);
    assert_eq!(
        t.edge_window(Right),
        Some(3),
        "entering the stack side snaps to its MRU window"
    );
    // moving the main window right promotes the top of the stack
    t.move_window(1, Right, true);
    assert_eq!(t.tiling_windows(), vec![2, 1, 3, 4]);
    // moving a stack window left makes it main
    t.move_window(4, Left, true);
    assert_eq!(t.tiling_windows(), vec![4, 2, 1, 3]);
    // master-stack roots are never wrapped in an implicit container
    assert_eq!(
        t.move_window(3, Down, true),
        windoz_tree::MoveOutcome::AtBoundary
    );
    assert_eq!(
        t.root_layout().0,
        windoz_types::ContainerLayout::MasterStack
    );
}
