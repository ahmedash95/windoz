//! Arena storage and the low-level tree primitives (bind / unbind / most-recently-used chain).
//!
//! Ported from AeroSpace (MIT), Sources/AppBundle/tree/TreeNode.swift and TreeNodeEx.swift.
//! Copyright (c) 2023 Nikita Bobko. AeroSpace is distributed under the MIT License.

use windoz_types::{ContainerLayout, Direction, Orientation, Rect, WindowId};

use crate::WorkspaceTree;

pub(crate) type NodeId = usize;

#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub parent: Option<NodeId>,
    /// AeroSpace "adaptiveWeight": the size share along the parent's orientation. After a
    /// layout pass it is expressed in points, but any positive scale works (layout distributes
    /// the difference to the available length additively, exactly like AeroSpace).
    pub weight: f64,
    pub kind: NodeKind,
}

#[derive(Debug, Clone)]
pub(crate) enum NodeKind {
    Window(WindowId),
    Container(ContainerData),
}

#[derive(Debug, Clone)]
pub(crate) struct ContainerData {
    pub layout: ContainerLayout,
    pub orientation: Orientation,
    pub children: Vec<NodeId>,
    /// Most-recently-used children, most recent LAST. May be a subset of `children`
    /// (AeroSpace falls back to the last child when it's empty).
    pub mru: Vec<NodeId>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Binding {
    pub parent: NodeId,
    pub weight: f64,
    pub index: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct FloatingWindow {
    pub id: WindowId,
    pub frame: Rect,
}

/// `WEIGHT_AUTO` in AeroSpace: average of the new siblings' weights, or 1 for an empty parent.
pub(crate) const WEIGHT_AUTO: Option<f64> = None;
/// `INDEX_BIND_LAST`
pub(crate) const INDEX_LAST: Option<usize> = None;

impl WorkspaceTree {
    // ----- arena -----

    pub(crate) fn alloc(&mut self, node: Node) -> NodeId {
        if let Some(id) = self.free.pop() {
            self.nodes[id] = Some(node);
            id
        } else {
            self.nodes.push(Some(node));
            self.nodes.len() - 1
        }
    }

    /// Release a detached node (and, defensively, anything still below it).
    pub(crate) fn dealloc(&mut self, id: NodeId) {
        if let Some(node) = self.nodes.get_mut(id).and_then(Option::take) {
            if let NodeKind::Container(c) = node.kind {
                for child in c.children {
                    self.dealloc(child);
                }
            }
            self.free.push(id);
        }
    }

    pub(crate) fn exists(&self, id: NodeId) -> bool {
        self.nodes.get(id).is_some_and(Option::is_some)
    }

    pub(crate) fn node(&self, id: NodeId) -> &Node {
        match self.nodes.get(id).and_then(Option::as_ref) {
            Some(n) => n,
            None => unreachable_node(id),
        }
    }

    pub(crate) fn node_mut(&mut self, id: NodeId) -> &mut Node {
        match self.nodes.get_mut(id).and_then(Option::as_mut) {
            Some(n) => n,
            None => unreachable_node(id),
        }
    }

    pub(crate) fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).parent
    }

    pub(crate) fn container(&self, id: NodeId) -> Option<&ContainerData> {
        match &self.node(id).kind {
            NodeKind::Container(c) => Some(c),
            NodeKind::Window(_) => None,
        }
    }

    pub(crate) fn container_mut(&mut self, id: NodeId) -> Option<&mut ContainerData> {
        match &mut self.node_mut(id).kind {
            NodeKind::Container(c) => Some(c),
            NodeKind::Window(_) => None,
        }
    }

    pub(crate) fn window_id(&self, id: NodeId) -> Option<WindowId> {
        match self.node(id).kind {
            NodeKind::Window(w) => Some(w),
            NodeKind::Container(_) => None,
        }
    }

    pub(crate) fn is_container(&self, id: NodeId) -> bool {
        self.container(id).is_some()
    }

    pub(crate) fn children(&self, id: NodeId) -> &[NodeId] {
        self.container(id)
            .map(|c| c.children.as_slice())
            .unwrap_or(&[])
    }

    pub(crate) fn root_data(&self) -> &ContainerData {
        match self.container(self.root) {
            Some(c) => c,
            None => unreachable_node(self.root),
        }
    }

    pub(crate) fn new_container(
        &mut self,
        layout: ContainerLayout,
        orientation: Orientation,
    ) -> NodeId {
        self.alloc(Node {
            parent: None,
            weight: 1.0,
            kind: NodeKind::Container(ContainerData {
                layout,
                orientation,
                children: Vec::new(),
                mru: Vec::new(),
            }),
        })
    }

    pub(crate) fn new_window_node(&mut self, w: WindowId) -> NodeId {
        self.alloc(Node {
            parent: None,
            weight: 1.0,
            kind: NodeKind::Window(w),
        })
    }

    /// Tiling node holding window `w`.
    pub(crate) fn find_window(&self, w: WindowId) -> Option<NodeId> {
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            match &self.node(id).kind {
                NodeKind::Window(x) if *x == w => return Some(id),
                NodeKind::Window(_) => {}
                NodeKind::Container(c) => stack.extend(c.children.iter().rev()),
            }
        }
        None
    }

    pub(crate) fn floating_index(&self, w: WindowId) -> Option<usize> {
        self.floating.iter().position(|f| f.id == w)
    }

    pub(crate) fn own_index(&self, id: NodeId) -> Option<usize> {
        let p = self.parent(id)?;
        self.children(p).iter().position(|&c| c == id)
    }

    /// `parentsWithSelf`
    pub(crate) fn ancestors_with_self(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = vec![id];
        let mut cur = id;
        while let Some(p) = self.parent(cur) {
            out.push(p);
            cur = p;
        }
        out
    }

    pub(crate) fn windows_below(&self, id: NodeId) -> Vec<WindowId> {
        let mut out = Vec::new();
        self.collect_windows(id, &mut out);
        out
    }

    fn collect_windows(&self, id: NodeId, out: &mut Vec<WindowId>) {
        match &self.node(id).kind {
            NodeKind::Window(w) => out.push(*w),
            NodeKind::Container(c) => {
                for &child in &c.children {
                    self.collect_windows(child, out);
                }
            }
        }
    }

    pub(crate) fn window_nodes_below(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            match &self.node(n).kind {
                NodeKind::Window(_) => out.push(n),
                NodeKind::Container(c) => stack.extend(c.children.iter().rev()),
            }
        }
        out
    }

    // ----- bind / unbind (TreeNode.swift) -----

    /// Detach `id` from its parent. Returns the previous binding.
    pub(crate) fn unbind(&mut self, id: NodeId) -> Option<Binding> {
        let parent = self.parent(id)?;
        let weight = self.node(id).weight;
        let c = self.container_mut(parent)?;
        let index = c.children.iter().position(|&x| x == id)?;
        c.children.remove(index);
        c.mru.retain(|&x| x != id);
        self.node_mut(id).parent = None;
        Some(Binding {
            parent,
            weight,
            index,
        })
    }

    /// Ported from AeroSpace (MIT), TreeNode.bind: unbind, compute WEIGHT_AUTO, insert, and
    /// mark as the most recent child (the MRU mark propagates to every ancestor).
    pub(crate) fn bind(
        &mut self,
        id: NodeId,
        parent: NodeId,
        weight: Option<f64>,
        index: Option<usize>,
    ) {
        self.unbind(id);
        let weight = match weight {
            Some(w) => w,
            None => {
                let siblings = self.children(parent);
                if siblings.is_empty() {
                    1.0
                } else {
                    siblings.iter().map(|&s| self.node(s).weight).sum::<f64>()
                        / siblings.len() as f64
                }
            }
        };
        let Some(c) = self.container_mut(parent) else {
            return;
        };
        let index = index.unwrap_or(c.children.len()).min(c.children.len());
        c.children.insert(index, id);
        let node = self.node_mut(id);
        node.parent = Some(parent);
        node.weight = weight;
        self.mark_mru(id);
    }

    /// Ported from AeroSpace (MIT), TreeNode.markAsMostRecentChild.
    pub(crate) fn mark_mru(&mut self, id: NodeId) {
        let mut cur = id;
        while let Some(p) = self.parent(cur) {
            if let Some(c) = self.container_mut(p) {
                c.mru.retain(|&x| x != cur);
                c.mru.push(cur);
            }
            cur = p;
        }
        if cur == self.root {
            self.floating_is_mru = false;
        }
    }

    /// `mostRecentChild`: MRU stack top, falling back to the last child.
    pub(crate) fn most_recent_child(&self, id: NodeId) -> Option<NodeId> {
        let c = self.container(id)?;
        c.mru.last().copied().or_else(|| c.children.last().copied())
    }

    /// Most recent child whose index lies in `from..` (master-stack's stack side).
    pub(crate) fn most_recent_child_from(&self, id: NodeId, from: usize) -> Option<NodeId> {
        let c = self.container(id)?;
        let in_range = |n: &NodeId| {
            c.children
                .iter()
                .position(|x| x == n)
                .is_some_and(|i| i >= from)
        };
        c.mru
            .iter()
            .rev()
            .find(|n| in_range(n))
            .copied()
            .or_else(|| c.children.get(from).copied())
    }

    /// `mostRecentWindowRecursive`
    pub(crate) fn most_recent_window_node(&self, id: NodeId) -> Option<NodeId> {
        let mut cur = id;
        loop {
            match &self.node(cur).kind {
                NodeKind::Window(_) => return Some(cur),
                NodeKind::Container(_) => cur = self.most_recent_child(cur)?,
            }
        }
    }

    pub(crate) fn root_mru_window(&self) -> Option<WindowId> {
        self.most_recent_window_node(self.root)
            .and_then(|n| self.window_id(n))
    }

    /// AeroSpace's literal `workspace.mostRecentWindowRecursive` (no fallbacks): the floating
    /// container may be the workspace's MRU child even when it's empty.
    pub(crate) fn workspace_mru_window_literal(&self) -> Option<WindowId> {
        if self.floating_is_mru {
            self.floating_mru.last().copied()
        } else {
            self.root_mru_window()
        }
    }

    pub(crate) fn mark_floating_mru(&mut self, w: WindowId) {
        self.floating_mru.retain(|&x| x != w);
        self.floating_mru.push(w);
        self.floating_is_mru = true;
    }

    pub(crate) fn remove_floating(&mut self, w: WindowId) -> Option<FloatingWindow> {
        let i = self.floating_index(w)?;
        self.floating_mru.retain(|&x| x != w);
        Some(self.floating.remove(i))
    }

    /// Exit AeroSpace fullscreen when the fullscreen window lost its place as the root's MRU
    /// window (AeroSpace does this during layout: layoutRecursive.swift).
    pub(crate) fn sync_fullscreen(&mut self) {
        if let Some((w, _)) = self.fullscreen {
            let keep = if self.floating_index(w).is_some() {
                true
            } else if self.find_window(w).is_some() {
                self.root_mru_window() == Some(w)
            } else {
                false
            };
            if !keep {
                self.fullscreen = None;
            }
        }
    }

    // ----- direction helpers (TreeNodeEx.swift closestParent) -----

    /// Index of the sibling of child `idx` of container `p` in `dir`, if any. Tiles and
    /// accordion: neighbours along the container orientation. Master-stack: main <-> stack
    /// along the orientation, and up/down (or left/right) inside the stack.
    pub(crate) fn sibling_index(&self, p: NodeId, idx: usize, dir: Direction) -> Option<usize> {
        let c = self.container(p)?;
        let n = c.children.len();
        let step = |i: usize| -> Option<usize> {
            let j = if dir.is_positive() {
                i.checked_add(1)?
            } else {
                i.checked_sub(1)?
            };
            (j < n).then_some(j)
        };
        match c.layout {
            ContainerLayout::Tiles | ContainerLayout::Accordion => {
                if c.orientation == dir.orientation() {
                    step(idx)
                } else {
                    None
                }
            }
            ContainerLayout::MasterStack => {
                if dir.orientation() == c.orientation {
                    match (idx, dir.is_positive()) {
                        (0, true) if n > 1 => Some(1),
                        (i, false) if i > 0 => Some(0),
                        _ => None,
                    }
                } else if idx >= 1 {
                    step(idx).filter(|&j| j >= 1)
                } else {
                    None
                }
            }
        }
    }

    /// Ported from AeroSpace (MIT), TreeNodeEx.closestParent(hasChildrenInDirection:withLayout:).
    /// Returns (parent, own index of the ancestor-or-self in it, sibling index).
    pub(crate) fn closest_parent(
        &self,
        id: NodeId,
        dir: Direction,
        layout: Option<ContainerLayout>,
    ) -> Option<(NodeId, usize, usize)> {
        let mut cur = id;
        loop {
            let p = self.parent(cur)?;
            let c = self.container(p)?;
            if layout.is_none_or(|l| c.layout == l) {
                let own = self.own_index(cur)?;
                if let Some(target) = self.sibling_index(p, own, dir) {
                    return Some((p, own, target));
                }
            }
            cur = p;
        }
    }

    /// Ported from AeroSpace (MIT), FocusCommand.swift findLeafWindowRecursive(snappedTo:).
    pub(crate) fn find_leaf_snapped(&self, id: NodeId, dir: Direction) -> Option<NodeId> {
        match &self.node(id).kind {
            NodeKind::Window(_) => Some(id),
            NodeKind::Container(c) => {
                let next = if dir.orientation() == c.orientation {
                    match c.layout {
                        ContainerLayout::Tiles | ContainerLayout::Accordion => {
                            if dir.is_positive() {
                                c.children.last().copied()
                            } else {
                                c.children.first().copied()
                            }
                        }
                        ContainerLayout::MasterStack => {
                            if dir.is_positive() && c.children.len() > 1 {
                                self.most_recent_child_from(id, 1)
                            } else {
                                c.children.first().copied()
                            }
                        }
                    }
                } else {
                    self.most_recent_child(id)
                };
                self.find_leaf_snapped(next?, dir)
            }
        }
    }
}

#[cold]
fn unreachable_node(id: NodeId) -> ! {
    // Arena ids never escape this crate, so a dangling id is an internal bug.
    panic!("windoz-tree: dangling node id {id}")
}

pub(crate) fn insertion_offset(dir: Direction) -> usize {
    if dir.is_positive() {
        1
    } else {
        0
    }
}
