//! Layout engine: turns the tree into frames.
//!
//! Tiles and accordion are ported from AeroSpace (MIT), Sources/AppBundle/layout/layoutRecursive.swift.
//! Copyright (c) 2023 Nikita Bobko. AeroSpace is distributed under the MIT License.
//!
//! Differences from AeroSpace, all deliberate:
//! - Edges are rounded to whole points at every level, and every child is computed from its
//!   parent's rounded rect, so windows that touch share the exact same edge (no 1px drift).
//! - Weights are not mutated by `layout` (it takes `&self`). AeroSpace stores `weight + delta`
//!   after every layout; because the delta is additive and identical for every sibling the
//!   result is the same. `materialize_weights` performs the store when an operation needs
//!   weights in points (resize).
//! - Degenerate weights (a child whose share went negative after resizes) are clamped so
//!   frames never leave the container.
//! - AeroSpace lays the workspace out with `height - 1` to dodge a macOS quirk with vertically
//!   stacked monitors; that's a platform concern and is not applied here.

use windoz_types::{ContainerLayout, Orientation, Point, Rect};

use crate::arena::{NodeId, NodeKind};
use crate::{LayoutGaps, WorkspaceTree};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LayoutCtx {
    pub rect: Rect,
    pub gaps: LayoutGaps,
    pub accordion_padding: f64,
}

/// Result of one layout pass, indexed by node id.
#[derive(Debug, Clone)]
pub(crate) struct LayoutPass {
    /// Rounded frame actually given to the node (gaps applied).
    pub physical: Vec<Option<Rect>>,
    /// AeroSpace "virtual" rect: the slot as if inner gaps were zero (unrounded).
    pub virtual_: Vec<Option<Rect>>,
    /// Weight after the additive delta, along the axis the parent splits on.
    pub effective_weight: Vec<Option<f64>>,
    /// Workspace rect minus outer gaps, rounded.
    pub tiling_rect: Rect,
}

pub(crate) fn along(r: &Rect, o: Orientation) -> (f64, f64) {
    match o {
        Orientation::Horizontal => (r.x, r.width),
        Orientation::Vertical => (r.y, r.height),
    }
}

pub(crate) fn proj(p: Point, o: Orientation) -> f64 {
    match o {
        Orientation::Horizontal => p.x,
        Orientation::Vertical => p.y,
    }
}

/// Rect whose span along `o` is `[start, end)` (rounded, clamped to `parent`) and whose other
/// axis is copied from `parent`.
fn span_rect(parent: &Rect, o: Orientation, start: f64, end: f64) -> Rect {
    let (lo, len) = along(parent, o);
    let hi = lo + len;
    let s = start.round().clamp(lo, hi);
    let e = end.round().clamp(s, hi);
    match o {
        Orientation::Horizontal => Rect::new(s, parent.y, e - s, parent.height),
        Orientation::Vertical => Rect::new(parent.x, s, parent.width, e - s),
    }
}

fn with_span(r: &Rect, o: Orientation, start: f64, len: f64) -> Rect {
    match o {
        Orientation::Horizontal => Rect::new(start, r.y, len, r.height),
        Orientation::Vertical => Rect::new(r.x, start, r.width, len),
    }
}

pub(crate) fn round_rect(r: Rect) -> Rect {
    let x = r.x.round();
    let y = r.y.round();
    let w = ((r.x + r.width).round() - x).max(0.0);
    let h = ((r.y + r.height).round() - y).max(0.0);
    Rect::new(x, y, w, h)
}

/// Workspace rect minus outer gaps (`visibleRectPaddedByOuterGaps`), rounded.
pub(crate) fn padded_rect(r: Rect, g: &LayoutGaps) -> Rect {
    round_rect(Rect::new(
        r.x + g.outer_left,
        r.y + g.outer_top,
        (r.width - g.outer_left - g.outer_right).max(0.0),
        (r.height - g.outer_top - g.outer_bottom).max(0.0),
    ))
}

pub(crate) fn inner_gap(g: &LayoutGaps, o: Orientation) -> f64 {
    match o {
        Orientation::Horizontal => g.inner_horizontal,
        Orientation::Vertical => g.inner_vertical,
    }
}

/// AeroSpace's weight distribution: every sibling gets the same additive delta so the weights
/// sum to `len`. If that leaves a negative share (only after extreme resizes) fall back to
/// clamping negatives to zero and scaling the rest proportionally.
fn effective_weights(weights: &[f64], len: f64) -> Vec<f64> {
    let n = weights.len() as f64;
    let sum: f64 = weights.iter().sum();
    let delta = (len - sum) / n;
    let eff: Vec<f64> = weights.iter().map(|w| w + delta).collect();
    if eff.iter().all(|e| *e >= 0.0 && e.is_finite()) {
        return eff;
    }
    let clamped: Vec<f64> = weights
        .iter()
        .map(|w| if w.is_finite() { w.max(0.0) } else { 0.0 })
        .collect();
    let total: f64 = clamped.iter().sum();
    if total <= 0.0 {
        return vec![len / n; weights.len()];
    }
    clamped.iter().map(|w| w / total * len).collect()
}

impl WorkspaceTree {
    pub(crate) fn compute_layout(&self, ctx: &LayoutCtx) -> LayoutPass {
        let n = self.nodes.len();
        let mut pass = LayoutPass {
            physical: vec![None; n],
            virtual_: vec![None; n],
            effective_weight: vec![None; n],
            tiling_rect: padded_rect(ctx.rect, &ctx.gaps),
        };
        let rect = pass.tiling_rect;
        self.layout_node(self.root, rect, rect, ctx, &mut pass);
        pass
    }

    fn layout_node(
        &self,
        id: NodeId,
        physical: Rect,
        virtual_: Rect,
        ctx: &LayoutCtx,
        pass: &mut LayoutPass,
    ) {
        pass.physical[id] = Some(physical);
        pass.virtual_[id] = Some(virtual_);
        let NodeKind::Container(c) = &self.node(id).kind else {
            return;
        };
        if c.children.is_empty() {
            return;
        }
        match c.layout {
            ContainerLayout::Tiles => {
                let g = inner_gap(&ctx.gaps, c.orientation);
                self.layout_tiles(&c.children, c.orientation, physical, virtual_, g, ctx, pass);
            }
            ContainerLayout::Accordion => self.layout_accordion(id, physical, virtual_, ctx, pass),
            ContainerLayout::MasterStack => {
                self.layout_master_stack(id, physical, virtual_, ctx, pass)
            }
        }
    }

    // Ported from AeroSpace (MIT), layoutRecursive.swift layoutTiles
    #[allow(clippy::too_many_arguments)]
    fn layout_tiles(
        &self,
        children: &[NodeId],
        o: Orientation,
        physical: Rect,
        virtual_: Rect,
        gap: f64,
        ctx: &LayoutCtx,
        pass: &mut LayoutPass,
    ) {
        let (start, len) = along(&physical, o);
        let weights: Vec<f64> = children.iter().map(|&c| self.node(c).weight).collect();
        let eff = effective_weights(&weights, len);
        let last = children.len() - 1;
        let mut boundary = start;
        let (mut vstart, _) = along(&virtual_, o);
        for (i, &child) in children.iter().enumerate() {
            pass.effective_weight[child] = Some(eff[i]);
            let next = if i == last {
                start + len
            } else {
                boundary + eff[i]
            };
            // Half of the inner gap is taken from each side of every inner boundary.
            let s = if i == 0 {
                boundary
            } else {
                boundary + gap / 2.0
            };
            let e = if i == last { next } else { next - gap / 2.0 };
            let child_physical = span_rect(&physical, o, s, e);
            // AeroSpace: the virtual rect takes its position from the virtual cursor and its
            // cross-axis size from the physical rect.
            let child_virtual = with_span(&physical, o, vstart, eff[i]);
            let child_virtual = match o {
                Orientation::Horizontal => Rect::new(
                    child_virtual.x,
                    virtual_.y,
                    child_virtual.width,
                    physical.height,
                ),
                Orientation::Vertical => Rect::new(
                    virtual_.x,
                    child_virtual.y,
                    physical.width,
                    child_virtual.height,
                ),
            };
            self.layout_node(child, child_physical, child_virtual, ctx, pass);
            boundary = next;
            vstart += eff[i];
        }
    }

    // Ported from AeroSpace (MIT), layoutRecursive.swift layoutAccordion
    fn layout_accordion(
        &self,
        id: NodeId,
        physical: Rect,
        virtual_: Rect,
        ctx: &LayoutCtx,
        pass: &mut LayoutPass,
    ) {
        let Some(c) = self.container(id) else { return };
        let Some(mru) = self.most_recent_child(id) else {
            return;
        };
        let Some(mru_index) = c.children.iter().position(|&x| x == mru) else {
            return;
        };
        let count = c.children.len();
        let last = count - 1;
        let padding = ctx.accordion_padding.max(0.0);
        let (start, len) = along(&physical, c.orientation);
        for (index, &child) in c.children.iter().enumerate() {
            let (l, r) = if index == 0 && count == 1 {
                (0.0, 0.0)
            } else if index == 0 {
                (0.0, padding)
            } else if index == last {
                (padding, 0.0)
            } else if index + 1 == mru_index {
                (0.0, 2.0 * padding)
            } else if index == mru_index + 1 {
                (2.0 * padding, 0.0)
            } else {
                (padding, padding)
            };
            let child_physical = span_rect(&physical, c.orientation, start + l, start + len - r);
            self.layout_node(child, child_physical, virtual_, ctx, pass);
        }
    }

    /// windoz-only master-stack: the first child is main and takes `main_ratio` of the
    /// container along its orientation; the rest are tiled in the opposite orientation.
    fn layout_master_stack(
        &self,
        id: NodeId,
        physical: Rect,
        virtual_: Rect,
        ctx: &LayoutCtx,
        pass: &mut LayoutPass,
    ) {
        let Some(c) = self.container(id) else { return };
        let o = c.orientation;
        let ratio = if self.master_stack.main_ratio.is_finite() {
            self.master_stack.main_ratio.clamp(0.0, 1.0)
        } else {
            0.6
        };
        let gap = inner_gap(&ctx.gaps, o);
        let (start, len) = along(&physical, o);
        let (vstart, _) = along(&virtual_, o);
        let split = start + ratio * len;
        let main = c.children[0];
        let main_virtual = with_span(&virtual_, o, vstart, ratio * len);
        if c.children.len() == 1 {
            if self.master_stack.keep_main_size_when_alone {
                // Same size as with a stack next to it, so it doesn't jump when one appears.
                let main_physical = span_rect(&physical, o, start, split - gap / 2.0);
                self.layout_node(main, main_physical, main_virtual, ctx, pass);
            } else {
                self.layout_node(main, physical, virtual_, ctx, pass);
            }
            return;
        }
        let main_physical = span_rect(&physical, o, start, split - gap / 2.0);
        self.layout_node(main, main_physical, main_virtual, ctx, pass);
        let stack_physical = span_rect(&physical, o, split + gap / 2.0, start + len);
        let stack_virtual = with_span(&virtual_, o, vstart + ratio * len, (1.0 - ratio) * len);
        let stack_gap = inner_gap(&ctx.gaps, o.opposite());
        self.layout_tiles(
            &c.children[1..],
            o.opposite(),
            stack_physical,
            stack_virtual,
            stack_gap,
            ctx,
            pass,
        );
    }

    /// Store the effective weights of the last layout (what AeroSpace's layoutTiles does as a
    /// side effect), so weights are expressed in points.
    pub(crate) fn materialize_weights(&mut self, ctx: &LayoutCtx) {
        let pass = self.compute_layout(ctx);
        for (id, w) in pass.effective_weight.iter().enumerate() {
            if let Some(w) = w {
                if let Some(Some(node)) = self.nodes.get_mut(id) {
                    node.weight = *w;
                }
            }
        }
    }

    /// Ported from AeroSpace (MIT), moveWithMouse.swift _findWindowRecursively.
    pub(crate) fn find_window_node_at(
        &self,
        p: Point,
        pass: &LayoutPass,
        use_virtual: bool,
    ) -> Option<NodeId> {
        let mut cur = self.root;
        loop {
            let c = self.container(cur)?;
            let target = match c.layout {
                ContainerLayout::Accordion => self.most_recent_child(cur),
                ContainerLayout::Tiles | ContainerLayout::MasterStack => {
                    c.children.iter().copied().find(|&child| {
                        let rects = if use_virtual {
                            &pass.virtual_
                        } else {
                            &pass.physical
                        };
                        rects[child].is_some_and(|r| r.contains(p))
                    })
                }
            }?;
            if self.is_container(target) {
                cur = target;
            } else {
                return Some(target);
            }
        }
    }
}
