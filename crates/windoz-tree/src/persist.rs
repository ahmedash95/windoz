//! Snapshots and the man-page style dump (`h_tiles\n├── window 1 …`), plus a parser for the
//! same format so tests (here and in windoz-core) can build trees from man-page examples.

use std::collections::HashSet;
use std::fmt::Write as _;

use windoz_types::{ContainerLayout, Orientation, Rect, WindowId};

use crate::arena::{FloatingWindow, NodeId, NodeKind};
use crate::{SnapshotNode, TreeSnapshot, WorkspaceTree};

pub(crate) fn layout_name(layout: ContainerLayout, o: Orientation) -> &'static str {
    match (layout, o) {
        (ContainerLayout::Tiles, Orientation::Horizontal) => "h_tiles",
        (ContainerLayout::Tiles, Orientation::Vertical) => "v_tiles",
        (ContainerLayout::Accordion, Orientation::Horizontal) => "h_accordion",
        (ContainerLayout::Accordion, Orientation::Vertical) => "v_accordion",
        (ContainerLayout::MasterStack, Orientation::Horizontal) => "h_master_stack",
        (ContainerLayout::MasterStack, Orientation::Vertical) => "v_master_stack",
    }
}

pub(crate) fn parse_layout_name(s: &str) -> Option<(ContainerLayout, Orientation)> {
    Some(match s {
        "h_tiles" => (ContainerLayout::Tiles, Orientation::Horizontal),
        "v_tiles" => (ContainerLayout::Tiles, Orientation::Vertical),
        "h_accordion" => (ContainerLayout::Accordion, Orientation::Horizontal),
        "v_accordion" => (ContainerLayout::Accordion, Orientation::Vertical),
        "h_master_stack" => (ContainerLayout::MasterStack, Orientation::Horizontal),
        "v_master_stack" => (ContainerLayout::MasterStack, Orientation::Vertical),
        _ => return None,
    })
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

pub(crate) fn fmt_rect(r: &Rect) -> String {
    format!(
        "{} {} {} {}",
        fmt_num(r.x),
        fmt_num(r.y),
        fmt_num(r.width),
        fmt_num(r.height)
    )
}

impl WorkspaceTree {
    pub(crate) fn snapshot_node(&self, id: NodeId) -> SnapshotNode {
        let node = self.node(id);
        match &node.kind {
            NodeKind::Window(w) => SnapshotNode::Window {
                id: *w,
                weight: node.weight,
            },
            NodeKind::Container(c) => SnapshotNode::Container {
                layout: c.layout,
                orientation: c.orientation,
                weight: node.weight,
                children: c
                    .children
                    .iter()
                    .map(|&ch| self.snapshot_node(ch))
                    .collect(),
            },
        }
    }

    pub(crate) fn to_snapshot_impl(&self) -> TreeSnapshot {
        TreeSnapshot {
            root: self.snapshot_node(self.root),
            floating: self.floating.iter().map(|f| (f.id, f.frame)).collect(),
            fullscreen: self.fullscreen.filter(|(w, _)| self.contains_impl(*w)),
        }
    }

    pub(crate) fn from_snapshot_impl(s: &TreeSnapshot, keep: &dyn Fn(WindowId) -> bool) -> Self {
        let (layout, orientation) = match &s.root {
            SnapshotNode::Container {
                layout,
                orientation,
                ..
            } => (*layout, *orientation),
            SnapshotNode::Window { .. } => (ContainerLayout::Tiles, Orientation::Horizontal),
        };
        let mut t = WorkspaceTree::new(layout, orientation);
        let mut seen = HashSet::new();
        match &s.root {
            SnapshotNode::Container {
                weight, children, ..
            } => {
                let root = t.root;
                t.node_mut(root).weight = *weight;
                for child in children {
                    t.build_snapshot_child(child, root, keep, &mut seen);
                }
            }
            window @ SnapshotNode::Window { .. } => {
                let root = t.root;
                t.build_snapshot_child(window, root, keep, &mut seen);
            }
        }
        for (w, frame) in &s.floating {
            if keep(*w) && seen.insert(*w) {
                t.floating.push(FloatingWindow {
                    id: *w,
                    frame: *frame,
                });
            }
        }
        // MRU: with no history, prefer the first child everywhere (so the first window is the
        // most recent one), which is what `most_recent_window` documents.
        let nodes = t.window_nodes_below(t.root);
        for &n in nodes.iter().rev() {
            t.mark_mru(n);
        }
        t.floating_mru = t.floating.iter().map(|f| f.id).rev().collect();
        t.floating_is_mru = nodes.is_empty() && !t.floating.is_empty();
        if let Some((w, no_outer_gaps)) = s.fullscreen {
            if keep(w) && t.contains_impl(w) {
                t.fullscreen = Some((w, no_outer_gaps));
                t.mark_focused_impl(w);
            }
        }
        t
    }

    /// Returns true if anything was attached.
    fn build_snapshot_child(
        &mut self,
        s: &SnapshotNode,
        parent: NodeId,
        keep: &dyn Fn(WindowId) -> bool,
        seen: &mut HashSet<WindowId>,
    ) -> bool {
        match s {
            SnapshotNode::Window { id, weight } => {
                if !keep(*id) || !seen.insert(*id) {
                    return false;
                }
                let n = self.new_window_node(*id);
                self.attach_raw(n, parent, *weight);
                true
            }
            SnapshotNode::Container {
                layout,
                orientation,
                weight,
                children,
            } => {
                let c = self.new_container(*layout, *orientation);
                self.attach_raw(c, parent, *weight);
                let mut any = false;
                for child in children {
                    any |= self.build_snapshot_child(child, c, keep, seen);
                }
                if !any {
                    self.unbind(c);
                    self.dealloc(c);
                }
                any
            }
        }
    }

    /// Append without touching MRU state.
    fn attach_raw(&mut self, id: NodeId, parent: NodeId, weight: f64) {
        if let Some(c) = self.container_mut(parent) {
            c.children.push(id);
        }
        let node = self.node_mut(id);
        node.parent = Some(parent);
        node.weight = weight;
    }

    pub(crate) fn dump_impl(&self, focused: Option<WindowId>) -> String {
        let mut out = String::new();
        self.dump_node(self.root, "", true, true, focused, &mut out);
        if !self.floating.is_empty() {
            out.push_str("floating\n");
            let last = self.floating.len() - 1;
            for (i, f) in self.floating.iter().enumerate() {
                let branch = if i == last {
                    "└── "
                } else {
                    "├── "
                };
                let _ = writeln!(
                    out,
                    "{branch}window {} [{}]{}",
                    f.id,
                    fmt_rect(&f.frame),
                    self.markers(f.id, focused)
                );
            }
        }
        out.pop(); // trailing newline
        out
    }

    fn markers(&self, w: WindowId, focused: Option<WindowId>) -> String {
        let mut s = String::new();
        if focused == Some(w) {
            s.push_str(" (focused)");
        }
        if let Some((f, no_outer_gaps)) = self.fullscreen {
            if f == w {
                s.push_str(if no_outer_gaps {
                    " (fullscreen, no-outer-gaps)"
                } else {
                    " (fullscreen)"
                });
            }
        }
        s
    }

    fn dump_node(
        &self,
        id: NodeId,
        prefix: &str,
        is_last: bool,
        is_root: bool,
        focused: Option<WindowId>,
        out: &mut String,
    ) {
        let label = match &self.node(id).kind {
            NodeKind::Window(w) => format!("window {w}{}", self.markers(*w, focused)),
            NodeKind::Container(c) => layout_name(c.layout, c.orientation).to_string(),
        };
        if is_root {
            let _ = writeln!(out, "{label}");
        } else {
            let branch = if is_last { "└── " } else { "├── " };
            let _ = writeln!(out, "{prefix}{branch}{label}");
        }
        let children = self.children(id);
        let child_prefix = if is_root {
            String::new()
        } else {
            format!("{prefix}{}", if is_last { "    " } else { "│   " })
        };
        for (i, &child) in children.iter().enumerate() {
            self.dump_node(
                child,
                &child_prefix,
                i + 1 == children.len(),
                false,
                focused,
                out,
            );
        }
    }

    /// Parse the `dump` format. Returns the tree and the `(focused)` window, if marked.
    pub(crate) fn from_dump_impl(s: &str) -> Result<(Self, Option<WindowId>), String> {
        enum Item {
            Window(WindowId, Option<Rect>),
            Container(ContainerLayout, Orientation),
        }
        let mut lines = s
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .peekable();
        let first = lines.next().ok_or("empty dump")?.trim();
        let (layout, orientation) =
            parse_layout_name(first).ok_or_else(|| format!("bad root `{first}`"))?;
        let mut t = WorkspaceTree::new(layout, orientation);
        let mut focused = None;
        let mut fullscreen = None;
        // stack of containers by depth (depth 0 = root)
        let mut stack: Vec<NodeId> = vec![t.root];
        let mut in_floating = false;
        for line in lines {
            if line.trim() == "floating" {
                in_floating = true;
                continue;
            }
            let chars: Vec<char> = line.chars().collect();
            let mut i = 0;
            let mut depth = 1;
            while i + 4 <= chars.len() {
                let chunk: String = chars[i..i + 4].iter().collect();
                if chunk == "│   " || chunk == "    " {
                    depth += 1;
                    i += 4;
                } else {
                    break;
                }
            }
            let rest: String = chars[i..].iter().collect();
            let body = rest
                .strip_prefix("├── ")
                .or_else(|| rest.strip_prefix("└── "))
                .ok_or_else(|| format!("bad line `{line}`"))?
                .trim();
            let mut text = body.to_string();
            let mut is_focused = false;
            let mut fs = None;
            for (marker, f) in [
                (" (focused)", None),
                (" (fullscreen, no-outer-gaps)", Some(true)),
                (" (fullscreen)", Some(false)),
            ] {
                if let Some(pos) = text.find(marker) {
                    text.replace_range(pos..pos + marker.len(), "");
                    match f {
                        None => is_focused = true,
                        Some(nog) => fs = Some(nog),
                    }
                }
            }
            let item = if let Some(w) = text.strip_prefix("window ") {
                let (id, frame) = match w.split_once('[') {
                    Some((id, frame)) => {
                        let nums: Vec<f64> = frame
                            .trim_end_matches(']')
                            .split_whitespace()
                            .map(|n| {
                                n.parse::<f64>()
                                    .map_err(|e| format!("bad frame `{line}`: {e}"))
                            })
                            .collect::<Result<_, _>>()?;
                        if nums.len() != 4 {
                            return Err(format!("bad frame `{line}`"));
                        }
                        (
                            id.trim(),
                            Some(Rect::new(nums[0], nums[1], nums[2], nums[3])),
                        )
                    }
                    None => (w.trim(), None),
                };
                Item::Window(
                    id.parse()
                        .map_err(|e| format!("bad window id `{line}`: {e}"))?,
                    frame,
                )
            } else {
                let (l, o) =
                    parse_layout_name(text.trim()).ok_or_else(|| format!("bad node `{line}`"))?;
                Item::Container(l, o)
            };
            if in_floating {
                let Item::Window(id, frame) = item else {
                    return Err(format!("container in floating: `{line}`"));
                };
                t.floating.push(FloatingWindow {
                    id,
                    frame: frame.unwrap_or(Rect::new(0.0, 0.0, 100.0, 100.0)),
                });
                t.floating_mru.insert(0, id);
            } else {
                if depth > stack.len() {
                    return Err(format!("bad indentation `{line}`"));
                }
                stack.truncate(depth);
                let parent = stack[depth - 1];
                match item {
                    Item::Window(id, _) => {
                        if t.contains_impl(id) {
                            return Err(format!("duplicate window {id}"));
                        }
                        let n = t.new_window_node(id);
                        t.attach_raw(n, parent, 1.0);
                    }
                    Item::Container(l, o) => {
                        let c = t.new_container(l, o);
                        t.attach_raw(c, parent, 1.0);
                        stack.push(c);
                    }
                }
            }
            if let Some(w) = id_of(&text) {
                if is_focused {
                    focused = Some(w);
                }
                if let Some(nog) = fs {
                    fullscreen = Some((w, nog));
                }
            }
        }
        let nodes = t.window_nodes_below(t.root);
        for &n in nodes.iter().rev() {
            t.mark_mru(n);
        }
        t.floating_is_mru = nodes.is_empty() && !t.floating.is_empty();
        if let Some(w) = focused {
            t.mark_focused_impl(w);
        }
        if let Some((w, nog)) = fullscreen {
            t.fullscreen = Some((w, nog));
            t.mark_focused_impl(w);
            if let Some(f) = focused {
                t.mark_focused_impl(f);
            }
        }
        Ok((t, focused))
    }
}

fn id_of(text: &str) -> Option<WindowId> {
    let w = text.strip_prefix("window ")?;
    w.split('[').next()?.trim().parse().ok()
}
