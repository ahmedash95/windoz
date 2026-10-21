#![allow(dead_code)]

use std::fmt::Write as _;

use windoz_tree::{LayoutGaps, NormalizeOpts, WorkspaceTree};
use windoz_types::{Rect, WindowId};

/// Strip the common leading indentation (and the leading/trailing blank lines) of a block.
pub fn dedent(s: &str) -> String {
    let lines: Vec<&str> = s.lines().collect();
    let start = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(0);
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map_or(0, |i| i + 1);
    let lines = &lines[start..end];
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| *c == ' ').count())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .map(|l| l.chars().skip(indent).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Build a tree from a man-page style block. Returns the tree and the `(focused)` window.
pub fn tree(s: &str) -> (WorkspaceTree, WindowId) {
    let (t, focused) = WorkspaceTree::from_dump(&dedent(s)).expect("valid dump");
    (t, focused.unwrap_or(0))
}

pub fn tree_nf(s: &str) -> WorkspaceTree {
    WorkspaceTree::from_dump(&dedent(s)).expect("valid dump").0
}

pub fn assert_tree(t: &WorkspaceTree, focused: WindowId, expected: &str) {
    assert_eq!(
        t.dump_with_focus(Some(focused)),
        dedent(expected),
        "\n--- actual ---\n{}\n",
        t.dump_with_focus(Some(focused))
    );
}

pub fn assert_dump(t: &WorkspaceTree, expected: &str) {
    assert_eq!(
        t.dump(),
        dedent(expected),
        "\n--- actual ---\n{}\n",
        t.dump()
    );
}

/// AeroSpace's test setup: both normalizations off.
pub const NORM_OFF: NormalizeOpts = NormalizeOpts {
    flatten_containers: false,
    opposite_orientation_for_nested_containers: false,
};
pub const NORM_ON: NormalizeOpts = NormalizeOpts {
    flatten_containers: true,
    opposite_orientation_for_nested_containers: true,
};

pub const SCREEN: Rect = Rect::new(0.0, 0.0, 1200.0, 800.0);

pub fn no_gaps() -> LayoutGaps {
    LayoutGaps::default()
}

pub fn gaps(inner: f64, outer: f64) -> LayoutGaps {
    LayoutGaps {
        inner_horizontal: inner,
        inner_vertical: inner,
        outer_left: outer,
        outer_right: outer,
        outer_top: outer,
        outer_bottom: outer,
    }
}

pub fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect::new(x, y, w, h)
}

pub fn frame_of(t: &WorkspaceTree, w: WindowId, rect: Rect, g: &LayoutGaps, pad: f64) -> Rect {
    t.layout(rect, g, pad)
        .into_iter()
        .find(|(id, _)| *id == w)
        .map(|(_, f)| f)
        .expect("window laid out")
}

pub fn fmt_frames(frames: &[(WindowId, Rect)]) -> String {
    let mut s = String::new();
    for (w, f) in frames {
        let _ = writeln!(
            s,
            "window {w}: x={} y={} w={} h={}",
            f.x, f.y, f.width, f.height
        );
    }
    s
}

/// Tree dump followed by the frames, for insta snapshots.
pub fn layout_report(t: &WorkspaceTree, rect: Rect, g: &LayoutGaps, pad: f64) -> String {
    format!(
        "rect: {} {} {} {}\ngaps: inner {}/{} outer {} {} {} {}\naccordion-padding: {pad}\n\n{}\n\n{}",
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        g.inner_horizontal,
        g.inner_vertical,
        g.outer_left,
        g.outer_top,
        g.outer_right,
        g.outer_bottom,
        t.dump(),
        fmt_frames(&t.layout(rect, g, pad))
    )
}
