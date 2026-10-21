//! Property tests: random operation sequences keep the tree's invariants.

mod common;

use std::collections::BTreeSet;

use common::*;
use proptest::prelude::*;
use windoz_tree::{
    ContainerTarget, InsertPosition, LayoutGaps, MasterStackOpts, NormalizeOpts, ResizeAxis,
    ResizeBy, SnapshotNode, WorkspaceTree,
};
use windoz_types::{ContainerLayout, Direction, Orientation, Point, Rect, WindowId};

#[derive(Debug, Clone)]
enum Op {
    InsertAppend,
    InsertAfter(usize),
    InsertBefore(usize),
    InsertFloating(i16, i16),
    Remove(usize),
    MakeFloating(usize),
    MakeTiling(usize),
    Focus(usize),
    Move(usize, Direction, bool),
    Swap(usize, usize),
    Join(usize, Direction),
    Split(usize, Orientation),
    Layout(Option<usize>, Option<ContainerLayout>, Option<Orientation>),
    MakeFirst(usize),
    Resize(usize, ResizeAxis, ResizeBy),
    ResizeToFrame(usize, i16, i16, i16, i16),
    Balance,
    Flatten,
    Normalize(bool, bool),
    Fullscreen(Option<usize>, bool),
    Neighbor(usize, Direction, bool),
    DropAt(i16, i16),
}

fn dir() -> impl Strategy<Value = Direction> {
    prop_oneof![
        Just(Direction::Left),
        Just(Direction::Right),
        Just(Direction::Up),
        Just(Direction::Down)
    ]
}

fn orientation() -> impl Strategy<Value = Orientation> {
    prop_oneof![Just(Orientation::Horizontal), Just(Orientation::Vertical)]
}

fn layout_kind(allow_accordion: bool) -> BoxedStrategy<ContainerLayout> {
    if allow_accordion {
        prop_oneof![
            Just(ContainerLayout::Tiles),
            Just(ContainerLayout::Accordion),
            Just(ContainerLayout::MasterStack)
        ]
        .boxed()
    } else {
        prop_oneof![
            Just(ContainerLayout::Tiles),
            Just(ContainerLayout::MasterStack)
        ]
        .boxed()
    }
}

fn op(allow_accordion: bool) -> impl Strategy<Value = Op> {
    let idx = 0usize..16;
    prop_oneof![
        4 => Just(Op::InsertAppend),
        3 => idx.clone().prop_map(Op::InsertAfter),
        1 => idx.clone().prop_map(Op::InsertBefore),
        1 => (-200i16..1400, -200i16..1000).prop_map(|(x, y)| Op::InsertFloating(x, y)),
        2 => idx.clone().prop_map(Op::Remove),
        1 => idx.clone().prop_map(Op::MakeFloating),
        1 => idx.clone().prop_map(Op::MakeTiling),
        2 => idx.clone().prop_map(Op::Focus),
        4 => (idx.clone(), dir(), any::<bool>()).prop_map(|(i, d, c)| Op::Move(i, d, c)),
        2 => (idx.clone(), idx.clone()).prop_map(|(a, b)| Op::Swap(a, b)),
        3 => (idx.clone(), dir()).prop_map(|(i, d)| Op::Join(i, d)),
        2 => (idx.clone(), orientation()).prop_map(|(i, o)| Op::Split(i, o)),
        2 => (proptest::option::of(idx.clone()), proptest::option::of(layout_kind(allow_accordion)), proptest::option::of(orientation()))
            .prop_map(|(i, l, o)| Op::Layout(i, l, o)),
        1 => idx.clone().prop_map(Op::MakeFirst),
        2 => (
            idx.clone(),
            prop_oneof![Just(ResizeAxis::Width), Just(ResizeAxis::Height), Just(ResizeAxis::Smart), Just(ResizeAxis::SmartOpposite)],
            prop_oneof![
                (1.0f64..400.0).prop_map(ResizeBy::Add),
                (1.0f64..400.0).prop_map(ResizeBy::Subtract),
                (0.0f64..1500.0).prop_map(ResizeBy::Set),
            ],
        )
            .prop_map(|(i, a, b)| Op::Resize(i, a, b)),
        1 => (idx.clone(), -50i16..1300, -50i16..900, 0i16..1300, 0i16..900).prop_map(|(i, x, y, w, h)| Op::ResizeToFrame(i, x, y, w, h)),
        1 => Just(Op::Balance),
        1 => Just(Op::Flatten),
        2 => (any::<bool>(), any::<bool>()).prop_map(|(a, b)| Op::Normalize(a, b)),
        1 => (proptest::option::of(idx.clone()), any::<bool>()).prop_map(|(i, n)| Op::Fullscreen(i, n)),
        1 => (idx.clone(), dir(), any::<bool>()).prop_map(|(i, d, f)| Op::Neighbor(i, d, f)),
        1 => (0i16..1200, 0i16..800).prop_map(|(x, y)| Op::DropAt(x, y)),
    ]
}

struct World {
    t: WorkspaceTree,
    windows: BTreeSet<WindowId>,
    next: WindowId,
}

impl World {
    fn pick(&self, i: usize) -> Option<WindowId> {
        if self.windows.is_empty() {
            return None;
        }
        self.windows.iter().nth(i % self.windows.len()).copied()
    }

    fn apply(&mut self, op: &Op, rect: Rect, g: &LayoutGaps) {
        let t = &mut self.t;
        match op.clone() {
            Op::InsertAppend => {
                self.next += 1;
                t.insert_tiling(self.next, InsertPosition::AppendToRoot);
                self.windows.insert(self.next);
            }
            Op::InsertAfter(i) | Op::InsertBefore(i) => {
                self.next += 1;
                let anchor = self
                    .windows
                    .iter()
                    .nth(i % self.windows.len().max(1))
                    .copied()
                    .unwrap_or(0);
                let pos = if matches!(op, Op::InsertAfter(_)) {
                    InsertPosition::After(anchor)
                } else {
                    InsertPosition::Before(anchor)
                };
                t.insert_tiling(self.next, pos);
                self.windows.insert(self.next);
            }
            Op::InsertFloating(x, y) => {
                self.next += 1;
                t.insert_floating(self.next, Rect::new(x as f64, y as f64, 300.0, 200.0));
                self.windows.insert(self.next);
            }
            Op::Remove(i) => {
                if let Some(w) = self.pick(i) {
                    assert!(self.t.remove(w));
                    self.windows.remove(&w);
                }
            }
            Op::MakeFloating(i) => {
                if let Some(w) = self.pick(i) {
                    self.t.make_floating(w, Rect::new(10.0, 10.0, 100.0, 100.0));
                }
            }
            Op::MakeTiling(i) => {
                if let Some(w) = self.pick(i) {
                    self.t.make_tiling(w);
                }
            }
            Op::Focus(i) => {
                if let Some(w) = self.pick(i) {
                    self.t.mark_focused(w);
                }
            }
            Op::Move(i, d, c) => {
                if let Some(w) = self.pick(i) {
                    self.t.move_window(w, d, c);
                }
            }
            Op::Swap(a, b) => {
                if let (Some(a), Some(b)) = (self.pick(a), self.pick(b)) {
                    self.t.swap(a, b);
                }
            }
            Op::Join(i, d) => {
                if let Some(w) = self.pick(i) {
                    self.t.join_with(w, d);
                }
            }
            Op::Split(i, o) => {
                if let Some(w) = self.pick(i) {
                    self.t.split(w, o, false);
                }
            }
            Op::Layout(i, l, o) => {
                let target = match i.and_then(|i| self.pick(i)) {
                    Some(w) => ContainerTarget::ParentOf(w),
                    None => ContainerTarget::Root,
                };
                self.t.set_container_layout(target, l, o);
            }
            Op::MakeFirst(i) => {
                if let Some(w) = self.pick(i) {
                    self.t.make_first_in_parent(w);
                }
            }
            Op::Resize(i, a, b) => {
                if let Some(w) = self.pick(i) {
                    self.t.resize(w, a, b, rect, g);
                }
            }
            Op::ResizeToFrame(i, x, y, w_, h) => {
                if let Some(w) = self.pick(i) {
                    self.t.resize_to_frame(
                        w,
                        Rect::new(x as f64, y as f64, w_ as f64, h as f64),
                        rect,
                        g,
                    );
                }
            }
            Op::Balance => self.t.balance(),
            Op::Flatten => self.t.flatten(),
            Op::Normalize(a, b) => self.t.normalize(NormalizeOpts {
                flatten_containers: a,
                opposite_orientation_for_nested_containers: b,
            }),
            Op::Fullscreen(i, n) => {
                let w = i.and_then(|i| self.pick(i));
                self.t.set_fullscreen(w, n);
            }
            Op::Neighbor(i, d, f) => {
                if let Some(w) = self.pick(i) {
                    let _ = self.t.layout(rect, g, 30.0);
                    if let Some(n) = self.t.neighbor(w, d, f) {
                        assert!(self.windows.contains(&n));
                    }
                    if let Some(n) = self.t.dfs_neighbor(w, true, true) {
                        assert!(self.windows.contains(&n));
                    }
                }
            }
            Op::DropAt(x, y) => {
                if let Some(w) = self.t.tiling_window_at(
                    Point {
                        x: x as f64,
                        y: y as f64,
                    },
                    rect,
                    g,
                    0.0,
                ) {
                    assert!(self.windows.contains(&w));
                }
            }
        }
    }
}

fn has_accordion(n: &SnapshotNode) -> bool {
    match n {
        SnapshotNode::Window { .. } => false,
        SnapshotNode::Container {
            layout, children, ..
        } => *layout == ContainerLayout::Accordion || children.iter().any(has_accordion),
    }
}

fn check_containers(
    n: &SnapshotNode,
    is_root: bool,
    parent: Option<Orientation>,
    opts: NormalizeOpts,
) {
    if let SnapshotNode::Container {
        layout,
        orientation,
        children,
        ..
    } = n
    {
        if !is_root {
            assert!(
                !children.is_empty(),
                "empty non-root container after normalize"
            );
            if opts.flatten_containers {
                assert!(
                    children.len() > 1,
                    "single-child container after flatten normalization"
                );
            }
        } else if opts.flatten_containers
            && children.len() == 1
            && *layout != ContainerLayout::MasterStack
        {
            assert!(
                matches!(children[0], SnapshotNode::Window { .. }),
                "root with a single container child"
            );
        }
        if opts.opposite_orientation_for_nested_containers {
            assert_ne!(
                Some(*orientation),
                parent,
                "nested container with its parent's orientation"
            );
        }
        for c in children {
            check_containers(c, false, Some(*orientation), opts);
        }
    }
}

fn overlap_area(a: &Rect, b: &Rect) -> f64 {
    let w = a.max_x().min(b.max_x()) - a.x.max(b.x);
    let h = a.max_y().min(b.max_y()) - a.y.max(b.y);
    if w > 0.0 && h > 0.0 {
        w * h
    } else {
        0.0
    }
}

fn check_invariants(world: &World, rect: Rect, g: &LayoutGaps) {
    let t = &world.t;
    // no lost, no duplicated window
    let all = t.all_windows();
    let set: BTreeSet<WindowId> = all.iter().copied().collect();
    assert_eq!(set.len(), all.len(), "duplicate window in {}", t.dump());
    assert_eq!(set, world.windows, "window set changed:\n{}", t.dump());
    for w in &all {
        assert!(t.contains(*w));
        assert_eq!(t.is_floating(*w), t.floating_windows().contains(w));
    }
    if let Some(m) = t.most_recent_window() {
        assert!(world.windows.contains(&m));
    } else {
        assert!(world.windows.is_empty());
    }

    // snapshot & dump round trip. `from_snapshot` prunes empty containers, which only exist
    // between an operation and the next normalize, so the exact round trip is checked on the
    // normalized tree (what gets persisted) and modulo pruning otherwise.
    let snap = t.to_snapshot();
    let restored = WorkspaceTree::from_snapshot(&snap, &|_| true);
    assert_eq!(restored.all_windows(), t.all_windows());
    let mut normalized = t.clone();
    normalized.normalize(NORM_OFF);
    let nsnap = normalized.to_snapshot();
    assert_eq!(
        WorkspaceTree::from_snapshot(&nsnap, &|_| true).to_snapshot(),
        nsnap
    );
    assert_eq!(
        restored.to_snapshot(),
        nsnap,
        "pruning == removing empty containers"
    );
    let dump = t.dump();
    let reparsed = WorkspaceTree::from_dump(&dump).expect("dump parses").0;
    assert_eq!(reparsed.dump(), dump);

    // normalization: idempotent, and establishes its invariants
    for opts in [
        NORM_ON,
        NORM_OFF,
        NormalizeOpts {
            flatten_containers: true,
            opposite_orientation_for_nested_containers: false,
        },
    ] {
        let mut n = t.clone();
        n.normalize(opts);
        let once = n.to_snapshot();
        n.normalize(opts);
        assert_eq!(n.to_snapshot(), once, "normalize not idempotent");
        check_containers(&once.root, true, None, opts);
        assert_eq!(
            n.all_windows().into_iter().collect::<BTreeSet<_>>(),
            world.windows
        );
    }

    // frames
    let mut n = t.clone();
    n.normalize(NORM_ON);
    let inner = Rect::new(
        (rect.x + g.outer_left).round(),
        (rect.y + g.outer_top).round(),
        (rect.max_x() - g.outer_right).round() - (rect.x + g.outer_left).round(),
        (rect.max_y() - g.outer_bottom).round() - (rect.y + g.outer_top).round(),
    );
    for tree in [t, &n] {
        let frames = tree.layout(rect, g, 30.0);
        assert_eq!(frames.len(), world.windows.len());
        let tiling: Vec<(WindowId, Rect)> = frames
            .iter()
            .copied()
            .filter(|(w, _)| !tree.is_floating(*w))
            .collect();
        let fullscreen = tree.fullscreen_window();
        for (w, f) in &tiling {
            if Some(*w) == fullscreen && tree.fullscreen_no_outer_gaps() {
                continue;
            }
            assert!(
                f.x >= inner.x
                    && f.y >= inner.y
                    && f.max_x() <= inner.max_x()
                    && f.max_y() <= inner.max_y(),
                "window {w} frame {f:?} outside {inner:?}\n{}",
                tree.dump()
            );
            assert!(f.width >= 0.0 && f.height >= 0.0);
            for v in [f.x, f.y, f.width, f.height] {
                assert_eq!(v, v.round(), "fractional frame");
            }
        }
        if !has_accordion(&tree.to_snapshot().root) {
            for (i, (wa, a)) in tiling.iter().enumerate() {
                for (wb, b) in &tiling[i + 1..] {
                    if fullscreen == Some(*wa) || fullscreen == Some(*wb) {
                        continue;
                    }
                    assert_eq!(
                        overlap_area(a, b),
                        0.0,
                        "windows {wa} and {wb} overlap\n{}",
                        tree.dump()
                    );
                }
            }
        }
    }
}

fn run(ops: &[Op], rect: Rect, g: LayoutGaps, ms: MasterStackOpts) {
    let mut world = World {
        t: WorkspaceTree::new(ContainerLayout::Tiles, Orientation::Horizontal),
        windows: BTreeSet::new(),
        next: 0,
    };
    world.t.set_master_stack_opts(ms);
    for op in ops {
        world.apply(op, rect, &g);
        check_invariants(&world, rect, &g);
    }
}

fn gaps_strategy() -> impl Strategy<Value = LayoutGaps> {
    prop_oneof![
        Just(LayoutGaps::default()),
        Just(gaps(10.0, 10.0)),
        Just(LayoutGaps {
            inner_horizontal: 7.0,
            inner_vertical: 5.0,
            outer_left: 5.0,
            outer_right: 3.0,
            outer_top: 2.5,
            outer_bottom: 9.0,
        })
    ]
}

fn rect_strategy() -> impl Strategy<Value = Rect> {
    prop_oneof![
        Just(SCREEN),
        Just(Rect::new(13.5, 25.0, 1001.0, 777.0)),
        Just(Rect::new(-1440.0, 0.0, 1440.0, 875.0))
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        // PROPTEST_CASES overrides (e.g. 20000 for a soak run)
        cases: std::env::var("PROPTEST_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(400),
        ..ProptestConfig::default()
    })]

    #[test]
    fn random_ops_keep_invariants(
        ops in proptest::collection::vec(op(true), 1..60),
        rect in rect_strategy(),
        g in gaps_strategy(),
        keep in any::<bool>(),
        ratio in 0.1f64..0.9,
    ) {
        run(&ops, rect, g, MasterStackOpts { main_ratio: ratio, keep_main_size_when_alone: keep });
    }

    #[test]
    fn random_ops_without_accordion_never_overlap(
        ops in proptest::collection::vec(op(false), 1..60),
        rect in rect_strategy(),
        g in gaps_strategy(),
    ) {
        run(&ops, rect, g, MasterStackOpts::default());
    }
}
