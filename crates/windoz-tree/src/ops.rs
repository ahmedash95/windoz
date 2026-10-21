//! Tree operations with AeroSpace semantics.
//!
//! Ported from AeroSpace (MIT): command/impl/MoveCommand.swift, JoinWithCommand.swift,
//! SplitCommand.swift, ResizeCommand.swift, BalanceSizesCommand.swift,
//! FlattenWorkspaceTreeCommand.swift, FocusCommand.swift, LayoutCommand.swift,
//! mouse/moveWithMouse.swift, mouse/resizeWithMouse.swift, tree/normalizeContainers.swift,
//! tree/TilingContainer.swift. Copyright (c) 2023 Nikita Bobko. MIT License.

use windoz_types::{ContainerLayout, Direction, Orientation, Point, Rect, WindowId};

use crate::arena::{insertion_offset, NodeId, NodeKind, INDEX_LAST, WEIGHT_AUTO};
use crate::layout::{along, proj, LayoutCtx};
use crate::{MoveOutcome, NormalizeOpts, ResizeAxis, ResizeBy, WorkspaceTree};

/// (parent, first sibling index, past-the-end sibling index)
type SiblingRange = (NodeId, usize, usize);

/// Mouse-resize noise threshold, in points (resizeWithMouse.swift).
const MOUSE_RESIZE_THRESHOLD: f64 = 5.0;

impl WorkspaceTree {
    // ----- focus -----

    pub(crate) fn neighbor_plain(&self, w: WindowId, dir: Direction) -> Option<WindowId> {
        let node = self.find_window(w)?;
        // Ported from AeroSpace (MIT), FocusCommand.swift (.direction case)
        let (p, _, target) = self.closest_parent(node, dir, None)?;
        let sibling = *self.children(p).get(target)?;
        let leaf = self.find_leaf_snapped(sibling, dir.opposite())?;
        self.window_id(leaf)
    }

    /// Ported from AeroSpace (MIT), FocusCommand.swift makeFloatingWindowsSeenAsTiling: floating
    /// windows are temporarily inserted into the smallest tiling container containing their
    /// center, then the regular tree navigation runs. Done on a scratch copy, so unlike
    /// AeroSpace it has no MRU side effects.
    pub(crate) fn neighbor_floating_as_tiling(
        &self,
        w: WindowId,
        dir: Direction,
        ctx: &LayoutCtx,
    ) -> Option<WindowId> {
        if self.floating.is_empty() {
            return self.neighbor_plain(w, dir);
        }
        let mut t = self.clone();
        let pass = t.compute_layout(ctx);
        let mru_before = t.workspace_mru_window_literal();

        struct Data {
            id: WindowId,
            center: Point,
            parent: NodeId,
            index: usize,
        }
        let mut data = Vec::new();
        for f in &t.floating {
            let center = f.frame.center();
            let target = coerce(center, &pass.tiling_rect)
                .and_then(|c| t.find_window_node_at(c, &pass, true));
            let placed = target.and_then(|target| {
                let parent = t.parent(target)?;
                let own = t.own_index(target)?;
                let c = t.container(parent)?;
                let target_center = pass.physical[target]?.center();
                let after = proj(center, c.orientation) >= proj(target_center, c.orientation);
                let index = match c.layout {
                    ContainerLayout::Tiles | ContainerLayout::MasterStack => {
                        if after {
                            own + 1
                        } else {
                            own
                        }
                    }
                    ContainerLayout::Accordion => {
                        if after {
                            c.children.len()
                        } else {
                            0
                        }
                    }
                };
                Some((parent, index))
            });
            let (parent, index) = placed.unwrap_or((t.root, 0));
            data.push(Data {
                id: f.id,
                center,
                parent,
                index,
            });
        }
        t.floating.clear();
        t.floating_mru.clear();
        // sortedBy { projection }.reversed()
        data.sort_by(|a, b| {
            let oa = t
                .container(a.parent)
                .map(|c| c.orientation)
                .unwrap_or(Orientation::Horizontal);
            let ob = t
                .container(b.parent)
                .map(|c| c.orientation)
                .unwrap_or(Orientation::Horizontal);
            proj(a.center, oa).total_cmp(&proj(b.center, ob))
        });
        data.reverse();
        for d in &data {
            let node = t.new_window_node(d.id);
            t.bind(node, d.parent, Some(1.0), Some(d.index));
        }
        if let Some(mru) = mru_before.and_then(|m| t.find_window(m)) {
            t.mark_mru(mru);
        }
        t.neighbor_plain(w, dir)
    }

    // ----- move -----

    /// Ported from AeroSpace (MIT), MoveCommand.swift.
    pub(crate) fn move_impl(
        &mut self,
        w: WindowId,
        dir: Direction,
        create_implicit_container: bool,
    ) -> MoveOutcome {
        let Some(node) = self.find_window(w) else {
            return MoveOutcome::AtBoundary;
        };
        let Some(parent) = self.parent(node) else {
            return MoveOutcome::AtBoundary;
        };
        let Some(own) = self.own_index(node) else {
            return MoveOutcome::AtBoundary;
        };
        if let Some(target_index) = self.sibling_index(parent, own, dir) {
            let target = self.children(parent)[target_index];
            if self.is_container(target) {
                self.deep_move_in(node, target, dir);
            } else {
                // "swap windows"
                if let Some(prev) = self.unbind(node) {
                    self.bind(node, parent, Some(prev.weight), Some(target_index));
                }
            }
            MoveOutcome::Moved
        } else {
            self.move_out(node, dir, create_implicit_container)
        }
    }

    fn move_out(
        &mut self,
        node: NodeId,
        dir: Direction,
        create_implicit_container: bool,
    ) -> MoveOutcome {
        // innerMostTilingContainer: the first ancestor whose parent splits along `dir`, or the root
        let mut cur = match self.parent(node) {
            Some(p) => p,
            None => return MoveOutcome::AtBoundary,
        };
        loop {
            match self.parent(cur) {
                None => break,
                Some(p)
                    if self
                        .container(p)
                        .is_some_and(|c| c.orientation == dir.orientation()) =>
                {
                    break
                }
                Some(p) => cur = p,
            }
        }
        match self.parent(cur) {
            Some(p) => {
                let Some(own) = self.own_index(cur) else {
                    return MoveOutcome::AtBoundary;
                };
                self.bind(node, p, WEIGHT_AUTO, Some(own + insertion_offset(dir)));
                MoveOutcome::Moved
            }
            None => {
                // Hit the workspace boundary. A master-stack root is never wrapped: that would
                // silently drop the user's layout preset.
                if create_implicit_container
                    && self.root_data().layout != ContainerLayout::MasterStack
                {
                    self.create_implicit_container_and_move(node, dir);
                    MoveOutcome::Moved
                } else {
                    MoveOutcome::AtBoundary
                }
            }
        }
    }

    fn create_implicit_container_and_move(&mut self, node: NodeId, dir: Direction) {
        let prev_root = self.root;
        // Force tiles layout
        let new_root = self.new_container(ContainerLayout::Tiles, dir.orientation());
        self.root = new_root;
        self.bind(prev_root, new_root, WEIGHT_AUTO, Some(0));
        self.bind(node, new_root, WEIGHT_AUTO, Some(insertion_offset(dir)));
    }

    fn deep_move_in(&mut self, node: NodeId, container: NodeId, dir: Direction) {
        // findDeepMoveInTargetRecursive
        let mut target = container;
        loop {
            match &self.node(target).kind {
                NodeKind::Window(_) => break,
                NodeKind::Container(c) if c.orientation == dir.orientation() => break,
                NodeKind::Container(_) => match self.most_recent_child(target) {
                    Some(next) => target = next,
                    None => break, // empty container (normalization removes these)
                },
            }
        }
        if self.is_container(target) {
            self.bind(node, target, WEIGHT_AUTO, Some(0));
        } else if let (Some(p), Some(i)) = (self.parent(target), self.own_index(target)) {
            self.bind(node, p, WEIGHT_AUTO, Some(i + 1));
        }
    }

    // ----- swap -----

    /// Ported from AeroSpace (MIT), moveWithMouse.swift swapWindows(mruDominant:_:). `a` ends up
    /// as the most recent one.
    pub(crate) fn swap_impl(&mut self, a: WindowId, b: WindowId) {
        if a == b {
            return;
        }
        let (na, nb) = (self.find_window(a), self.find_window(b));
        let (fa, fb) = (self.floating_index(a), self.floating_index(b));
        match (na, nb, fa, fb) {
            (Some(na), Some(nb), _, _) => {
                let (Some(binding_b), Some(binding_a)) = (self.unbind(nb), self.unbind(na)) else {
                    return;
                };
                self.bind(
                    nb,
                    binding_a.parent,
                    Some(binding_a.weight),
                    Some(binding_a.index),
                );
                self.bind(
                    na,
                    binding_b.parent,
                    Some(binding_b.weight),
                    Some(binding_b.index),
                );
            }
            (Some(na), None, None, Some(fb)) => {
                // a tiling, b floating: b takes a's tiling slot, a floats at b's frame
                let frame = self.floating[fb].frame;
                self.floating[fb].id = a;
                self.floating_mru.retain(|&x| x != b);
                if let NodeKind::Window(id) = &mut self.node_mut(na).kind {
                    *id = b;
                }
                self.mark_mru(na);
                self.floating[fb].frame = frame;
                self.mark_floating_mru(a);
            }
            (None, Some(nb), Some(fa), None) => {
                let frame = self.floating[fa].frame;
                self.floating[fa].id = b;
                self.floating_mru.retain(|&x| x != a);
                self.mark_floating_mru(b);
                self.floating[fa].frame = frame;
                if let NodeKind::Window(id) = &mut self.node_mut(nb).kind {
                    *id = a;
                }
                self.mark_mru(nb);
            }
            (None, None, Some(fa), Some(fb)) => {
                // two floating windows: exchange frames (positions)
                let (ra, rb) = (self.floating[fa].frame, self.floating[fb].frame);
                self.floating[fa].frame = rb;
                self.floating[fb].frame = ra;
                self.mark_floating_mru(b);
                self.mark_floating_mru(a);
            }
            _ => {}
        }
    }

    // ----- join-with / split -----

    /// Ported from AeroSpace (MIT), JoinWithCommand.swift.
    pub(crate) fn join_with_impl(&mut self, w: WindowId, dir: Direction) -> bool {
        let Some(node) = self.find_window(w) else {
            return false;
        };
        let Some((parent, _, target_index)) = self.closest_parent(node, dir, None) else {
            return false;
        };
        let target = self.children(parent)[target_index];
        let Some(prev) = self.unbind(target) else {
            return false;
        };
        let Some(parent_orientation) = self.container(parent).map(|c| c.orientation) else {
            return false;
        };
        let new_parent = self.new_container(ContainerLayout::Tiles, parent_orientation.opposite());
        self.bind(new_parent, parent, Some(prev.weight), Some(prev.index));
        self.unbind(node);
        self.bind(target, new_parent, WEIGHT_AUTO, Some(0));
        self.bind(
            node,
            new_parent,
            WEIGHT_AUTO,
            if dir.is_positive() {
                Some(0)
            } else {
                INDEX_LAST
            },
        );
        true
    }

    /// Ported from AeroSpace (MIT), SplitCommand.swift.
    pub(crate) fn split_impl(
        &mut self,
        w: WindowId,
        orientation: Orientation,
        flatten_enabled: bool,
    ) -> bool {
        if flatten_enabled {
            return false;
        }
        let Some(node) = self.find_window(w) else {
            return false;
        };
        let Some(parent) = self.parent(node) else {
            return false;
        };
        if self.children(parent).len() == 1 {
            self.change_orientation(parent, orientation)
        } else {
            let Some(prev) = self.unbind(node) else {
                return false;
            };
            let new_parent = self.new_container(ContainerLayout::Tiles, orientation);
            self.bind(new_parent, parent, Some(prev.weight), Some(prev.index));
            self.bind(node, new_parent, WEIGHT_AUTO, Some(0));
            true
        }
    }

    /// Ported from AeroSpace (MIT), TilingContainer.changeOrientation. With the
    /// opposite-orientation normalization on, every ancestor flips too so the alternation holds.
    pub(crate) fn change_orientation(&mut self, container: NodeId, target: Orientation) -> bool {
        let Some(current) = self.container(container).map(|c| c.orientation) else {
            return false;
        };
        if current == target {
            return false;
        }
        if self
            .normalize_opts
            .opposite_orientation_for_nested_containers
        {
            let mut o = target;
            for id in self.ancestors_with_self(container) {
                if let Some(c) = self.container_mut(id) {
                    c.orientation = o;
                    o = o.opposite();
                }
            }
        } else if let Some(c) = self.container_mut(container) {
            c.orientation = target;
        }
        true
    }

    // ----- resize -----

    /// Ported from AeroSpace (MIT), ResizeCommand.swift. Weights are first materialized in
    /// points (what AeroSpace's last layout pass did), so `Set` is an absolute size.
    pub(crate) fn resize_impl(
        &mut self,
        w: WindowId,
        axis: ResizeAxis,
        by: ResizeBy,
        ctx: &LayoutCtx,
    ) -> bool {
        let Some(node) = self.find_window(w) else {
            return false;
        };
        let parent_tiles_orientation = |t: &Self, n: NodeId| -> Option<Orientation> {
            let p = t.parent(n)?;
            let c = t.container(p)?;
            (c.layout == ContainerLayout::Tiles).then_some(c.orientation)
        };
        let candidates: Vec<(NodeId, Orientation)> = self
            .ancestors_with_self(node)
            .into_iter()
            .filter_map(|n| parent_tiles_orientation(self, n).map(|o| (n, o)))
            .collect();
        let pick = |o: Orientation| candidates.iter().find(|(_, po)| *po == o).copied();
        let chosen = match axis {
            ResizeAxis::Width => pick(Orientation::Horizontal),
            ResizeAxis::Height => pick(Orientation::Vertical),
            ResizeAxis::Smart => candidates.first().copied(),
            ResizeAxis::SmartOpposite => candidates.first().and_then(|(_, o)| pick(o.opposite())),
        };
        let Some((target, _)) = chosen else {
            return false;
        };
        let Some(parent) = self.parent(target) else {
            return false;
        };
        let n = self.children(parent).len();
        if n < 2 {
            return false;
        }
        self.materialize_weights(ctx);
        let current = self.node(target).weight;
        let diff = match by {
            ResizeBy::Set(v) => v - current,
            ResizeBy::Add(v) => v,
            ResizeBy::Subtract(v) => -v,
        };
        if !diff.is_finite() {
            return false;
        }
        let child_diff = diff / (n - 1) as f64;
        for sibling in self.children(parent).to_vec() {
            if sibling != target {
                self.node_mut(sibling).weight -= child_diff;
            }
        }
        self.node_mut(target).weight += diff;
        true
    }

    /// Ported from AeroSpace (MIT), resizeWithMouse.swift. Stateless: the "before" state is the
    /// current layout, so calling it again with the same frame is a no-op.
    pub(crate) fn resize_to_frame_impl(&mut self, w: WindowId, frame: Rect, ctx: &LayoutCtx) {
        let Some(node) = self.find_window(w) else {
            return;
        };
        self.materialize_weights(ctx);
        let pass = self.compute_layout(ctx);
        let Some(last) = pass.physical[node] else {
            return;
        };
        let tiles = Some(ContainerLayout::Tiles);
        let l = self.closest_parent(node, Direction::Left, tiles);
        let d = self.closest_parent(node, Direction::Down, tiles);
        let u = self.closest_parent(node, Direction::Up, tiles);
        let r = self.closest_parent(node, Direction::Right, tiles);
        let count = |t: &Self, p: NodeId| t.children(p).len();
        let table: [(f64, Option<SiblingRange>); 4] = [
            (
                last.min_x() - frame.min_x(),
                l.map(|(p, own, _)| (p, 0, own)),
            ),
            (
                frame.max_y() - last.max_y(),
                d.map(|(p, own, _)| (p, own + 1, count(self, p))),
            ),
            (
                last.min_y() - frame.min_y(),
                u.map(|(p, own, _)| (p, 0, own)),
            ),
            (
                frame.max_x() - last.max_x(),
                r.map(|(p, own, _)| (p, own + 1, count(self, p))),
            ),
        ];
        for (diff, range) in table {
            let Some((parent, start, past_end)) = range else {
                continue;
            };
            if past_end <= start || diff.abs() <= MOUSE_RESIZE_THRESHOLD {
                continue;
            }
            let sibling_diff = diff / (past_end - start) as f64;
            let Some(orientation) = self.container(parent).map(|c| c.orientation) else {
                continue;
            };
            for id in self.ancestors_with_self(node) {
                if id == parent {
                    break;
                }
                let grows = self
                    .parent(id)
                    .and_then(|p| self.container(p))
                    .is_some_and(|c| {
                        c.orientation == orientation && c.layout == ContainerLayout::Tiles
                    });
                if grows {
                    self.node_mut(id).weight += diff;
                }
            }
            let siblings: Vec<NodeId> = self.children(parent)[start..past_end].to_vec();
            for sibling in siblings {
                self.node_mut(sibling).weight -= sibling_diff;
            }
        }
    }

    // ----- balance / flatten -----

    /// Ported from AeroSpace (MIT), BalanceSizesCommand.swift. Master-stack: the stack is
    /// balanced like tiles.
    pub(crate) fn balance_node(&mut self, id: NodeId) {
        let Some(c) = self.container(id) else { return };
        let layout = c.layout;
        for child in c.children.clone() {
            if layout != ContainerLayout::Accordion {
                self.node_mut(child).weight = 1.0;
            }
            if self.is_container(child) {
                self.balance_node(child);
            }
        }
    }

    /// Ported from AeroSpace (MIT), FlattenWorkspaceTreeCommand.swift. The containers left
    /// empty are removed right away (normalization would do it anyway).
    pub(crate) fn flatten_impl(&mut self) {
        let root = self.root;
        for n in self.window_nodes_below(root) {
            self.bind(n, root, Some(1.0), INDEX_LAST);
        }
        for child in self.children(root).to_vec() {
            if self.is_container(child) {
                self.unbind(child);
                self.dealloc(child);
            }
        }
    }

    // ----- normalization -----

    /// Ported from AeroSpace (MIT), normalizeContainers.swift.
    pub(crate) fn normalize_impl(&mut self, opts: NormalizeOpts) {
        self.normalize_opts = opts;
        // AeroSpace checks for a single child before recursing, so a container that loses an
        // empty sibling during the pass is only flattened on the next refresh. Repeating the
        // pass reaches that state now, which makes `normalize` idempotent.
        for _ in 0..64 {
            let before = self.structure_signature();
            self.unbind_empty_and_auto_flatten(self.root);
            if self.structure_signature() == before {
                break;
            }
        }
        if opts.opposite_orientation_for_nested_containers {
            self.normalize_opposite_orientation(self.root);
        }
    }

    /// Container/child structure (ignores weights and MRU).
    fn structure_signature(&self) -> Vec<(NodeId, Vec<NodeId>)> {
        let mut out = Vec::new();
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            if let Some(c) = self.container(id) {
                out.push((id, c.children.clone()));
                stack.extend(c.children.iter().copied());
            }
        }
        out
    }

    fn unbind_empty_and_auto_flatten(&mut self, id: NodeId) {
        let is_root = id == self.root;
        let Some(c) = self.container(id) else { return };
        let single = (c.children.len() == 1).then(|| c.children[0]);
        let keep_root = is_root && c.layout == ContainerLayout::MasterStack;
        if let Some(child) = single.filter(|&ch| {
            self.normalize_opts.flatten_containers
                && (self.is_container(ch) || !is_root)
                && !keep_root
        }) {
            self.unbind(child);
            if is_root {
                // The child container becomes the workspace root. The workspace-level MRU
                // (tiling vs floating) is unchanged: AeroSpace marks the child, then restores.
                let weight = self.node(id).weight;
                self.root = child;
                self.node_mut(child).weight = weight;
                self.dealloc(id);
                self.unbind_empty_and_auto_flatten(child);
            } else {
                let Some(parent) = self.parent(id) else {
                    return;
                };
                let mru = self.most_recent_child(parent);
                let Some(prev) = self.unbind(id) else { return };
                self.bind(child, prev.parent, Some(prev.weight), Some(prev.index));
                self.dealloc(id);
                self.unbind_empty_and_auto_flatten(child);
                // The recursion may have removed `child` (an emptied container); marking an
                // unbound node is a no-op in AeroSpace.
                let restore = match mru {
                    Some(m) if m != id => m,
                    _ => child,
                };
                if self.exists(restore) {
                    self.mark_mru(restore);
                }
            }
        } else {
            for child in c.children.clone() {
                if self.exists(child) && self.is_container(child) {
                    self.unbind_empty_and_auto_flatten(child);
                }
            }
            if !is_root && self.children(id).is_empty() {
                self.unbind(id);
                self.dealloc(id);
            }
        }
    }

    fn normalize_opposite_orientation(&mut self, id: NodeId) {
        let parent_orientation = self
            .parent(id)
            .and_then(|p| self.container(p))
            .map(|c| c.orientation);
        if let Some(c) = self.container_mut(id) {
            if Some(c.orientation) == parent_orientation {
                c.orientation = c.orientation.opposite();
            }
        }
        for child in self.children(id).to_vec() {
            if self.is_container(child) {
                self.normalize_opposite_orientation(child);
            }
        }
    }
}

/// AeroSpace CGPoint.coerce(in:): clamp into the rect, `nil` for an empty rect.
fn coerce(p: Point, r: &Rect) -> Option<Point> {
    let (x0, w) = along(r, Orientation::Horizontal);
    let (y0, h) = along(r, Orientation::Vertical);
    if w < 1.0 || h < 1.0 {
        return None;
    }
    Some(Point {
        x: p.x.clamp(x0, x0 + w - 1.0),
        y: p.y.clamp(y0, y0 + h - 1.0),
    })
}
