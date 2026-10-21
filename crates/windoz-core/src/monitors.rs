//! Monitors: ordering, `main`/`secondary`/number/regex patterns, relative lookup, per-monitor
//! gaps and the hide corner.

use std::collections::BTreeMap;

use regex::RegexBuilder;
use windoz_command::{MonitorPattern, MonitorTarget, NextPrev};
use windoz_config::GapValue;
use windoz_tree::LayoutGaps;
use windoz_types::{Direction, MonitorInfo, Orientation, Point, Rect};

use crate::model::{distance_to_rect, point_key, Mon, PointKey};
use crate::state::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HideCorner {
    BottomLeft,
    BottomRight,
}

/// Case-insensitive regex "contains" match (AeroSpace `contains(caseInsensitiveRegex:)`).
pub(crate) fn regex_contains(haystack: &str, pattern: &str) -> Result<bool, String> {
    RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build()
        .map(|re| re.is_match(haystack))
        .map_err(|e| format!("Can't parse regex '{pattern}': {e}"))
}

fn relation_orientation(a: &Rect, b: &Rect) -> Orientation {
    // Ported from AeroSpace (MIT), FocusMonitorCommand.swift `relation(to:)`: monitors whose
    // vertical ranges overlap are side by side.
    let overlaps = a.min_y() < b.max_y() && b.min_y() < a.max_y();
    if overlaps {
        Orientation::Horizontal
    } else {
        Orientation::Vertical
    }
}

impl State {
    pub fn set_fallback_monitor(&mut self) {
        let r = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        self.monitors = vec![Mon {
            info: MonitorInfo {
                display_id: 0,
                name: "Unknown Monitor".to_string(),
                appkit_screen_index: 1,
                frame: r,
                visible_frame: r,
                is_main: true,
            },
            id: 1,
        }];
        self.fallback_monitor = true;
    }

    /// Replace the monitor list (sorted left-to-right, then top-to-bottom).
    pub fn set_monitor_infos(&mut self, mut infos: Vec<MonitorInfo>) {
        if infos.is_empty() {
            // Never run without a monitor; keep the previous ones.
            tracing::warn!("platform reported zero monitors, keeping the previous list");
            return;
        }
        infos.sort_by(|a, b| {
            a.frame
                .x
                .partial_cmp(&b.frame.x)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(
                    a.frame
                        .y
                        .partial_cmp(&b.frame.y)
                        .unwrap_or(std::cmp::Ordering::Equal),
                )
        });
        self.monitors = infos
            .into_iter()
            .enumerate()
            .map(|(i, info)| Mon {
                info,
                id: i as u32 + 1,
            })
            .collect();
        self.fallback_monitor = false;
    }

    pub fn main_monitor_index(&self) -> usize {
        self.monitors
            .iter()
            .position(|m| m.info.is_main)
            .unwrap_or(0)
    }

    pub fn monitor_index_by_key(&self, k: PointKey) -> Option<usize> {
        self.monitors.iter().position(|m| m.key() == k)
    }

    /// Monitor containing the point, else the nearest one (AeroSpace `monitorApproximation`).
    pub fn monitor_approx(&self, p: Point) -> usize {
        if let Some(i) = self.monitors.iter().position(|m| m.rect().contains(p)) {
            return i;
        }
        let mut best = 0;
        let mut best_d = f64::MAX;
        for (i, m) in self.monitors.iter().enumerate() {
            let d = distance_to_rect(p, &m.rect());
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
        best
    }

    pub fn monitor_approx_key(&self, k: PointKey) -> usize {
        if let Some(i) = self.monitor_index_by_key(k) {
            return i;
        }
        self.monitor_approx(crate::model::key_point(k))
    }

    /// Ported from AeroSpace (MIT), MonitorDescriptionEx.swift.
    pub fn resolve_monitor_pattern(&self, p: &MonitorPattern) -> Option<usize> {
        match p {
            MonitorPattern::Main => Some(self.main_monitor_index()),
            MonitorPattern::Secondary => {
                if self.monitors.len() == 2 {
                    let main = self.main_monitor_index();
                    (0..2).find(|&i| i != main)
                } else {
                    None
                }
            }
            MonitorPattern::Number(n) => {
                let n = *n as usize;
                if n >= 1 && n <= self.monitors.len() {
                    Some(n - 1)
                } else {
                    None
                }
            }
            MonitorPattern::Regex(re) => self
                .monitors
                .iter()
                .position(|m| regex_contains(&m.info.name, re).unwrap_or(false)),
        }
    }

    pub fn resolve_monitor_patterns(&self, ps: &[MonitorPattern]) -> Option<usize> {
        ps.iter().find_map(|p| self.resolve_monitor_pattern(p))
    }

    /// Monitors in the given direction (plus the current one), and the target index in that
    /// list (may be out of range). Ported from AeroSpace (MIT), `findRelativeMonitor`.
    pub fn find_relative_monitor(&self, current: usize, dir: Direction) -> (Vec<usize>, isize) {
        let cur_rect = self.monitors[current].rect();
        let list: Vec<usize> = (0..self.monitors.len())
            .filter(|&i| {
                i == current
                    || relation_orientation(&self.monitors[i].rect(), &cur_rect)
                        == dir.orientation()
            })
            .collect();
        let pos = list.iter().position(|&i| i == current).unwrap_or(0) as isize;
        let offset = if dir.is_positive() { 1 } else { -1 };
        (list, pos + offset)
    }

    /// Resolve a `MonitorTarget` relative to `current`. Ported from AeroSpace (MIT),
    /// FocusMonitorCommand.swift `MonitorTarget.resolve`.
    pub fn resolve_monitor_target(
        &self,
        t: &MonitorTarget,
        current: usize,
        wrap: bool,
    ) -> Result<usize, String> {
        match t {
            MonitorTarget::Direction(dir) => {
                let (list, idx) = self.find_relative_monitor(current, *dir);
                let n = list.len() as isize;
                let target = if wrap {
                    if n == 0 {
                        None
                    } else {
                        Some(list[idx.rem_euclid(n) as usize])
                    }
                } else if idx >= 0 && idx < n {
                    Some(list[idx as usize])
                } else {
                    None
                };
                target.ok_or_else(|| format!("No monitors in direction {}", direction_name(*dir)))
            }
            MonitorTarget::NextPrev(np) => {
                let n = self.monitors.len() as isize;
                let idx = current as isize + if *np == NextPrev::Next { 1 } else { -1 };
                if wrap {
                    Ok(idx.rem_euclid(n) as usize)
                } else if idx >= 0 && idx < n {
                    Ok(idx as usize)
                } else {
                    Err("Can't find target monitor".to_string())
                }
            }
            MonitorTarget::Patterns(ps) => self
                .resolve_monitor_patterns(ps)
                .ok_or_else(|| "None of the monitors match the pattern(s)".to_string()),
        }
    }

    fn gap_for(&self, v: &GapValue, monitor: usize) -> f64 {
        match v {
            GapValue::Constant(n) => *n as f64,
            GapValue::PerMonitor { rules, default } => {
                for (pat, n) in rules {
                    if self.resolve_monitor_pattern(pat) == Some(monitor) {
                        return *n as f64;
                    }
                }
                *default as f64
            }
        }
    }

    pub fn gaps_for_monitor(&self, monitor: usize) -> LayoutGaps {
        let g = &self.config.gaps;
        LayoutGaps {
            inner_horizontal: self.gap_for(&g.inner_horizontal, monitor),
            inner_vertical: self.gap_for(&g.inner_vertical, monitor),
            outer_left: self.gap_for(&g.outer_left, monitor),
            outer_right: self.gap_for(&g.outer_right, monitor),
            outer_top: self.gap_for(&g.outer_top, monitor),
            outer_bottom: self.gap_for(&g.outer_bottom, monitor),
        }
    }

    /// Ported from AeroSpace (MIT), refresh.swift `layoutWorkspaces`: pick the bottom corner that
    /// isn't shared with a neighbouring monitor.
    pub fn hide_corner(&self, monitor: usize) -> HideCorner {
        let m = self.monitors[monitor].rect();
        let x_off = m.width * 0.1;
        let y_off = m.height * 0.1;
        let br = Point {
            x: m.max_x(),
            y: m.max_y(),
        };
        let bl = Point {
            x: m.min_x(),
            y: m.max_y(),
        };
        let pts_r = [
            Point {
                x: br.x + 2.0,
                y: br.y - y_off,
            },
            Point {
                x: br.x - x_off,
                y: br.y + 2.0,
            },
            Point {
                x: br.x + 2.0,
                y: br.y + 2.0,
            },
        ];
        let pts_l = [
            Point {
                x: bl.x - 2.0,
                y: bl.y - y_off,
            },
            Point {
                x: bl.x + x_off,
                y: bl.y + 2.0,
            },
            Point {
                x: bl.x - 2.0,
                y: bl.y + 2.0,
            },
        ];
        let score = |pts: &[Point; 3]| -> i32 {
            self.monitors
                .iter()
                .map(|mon| {
                    let r = mon.rect();
                    let c = |p: Point| if r.contains(p) { 1 } else { 0 };
                    c(pts[0]) + c(pts[1]) + 10 * c(pts[2])
                })
                .sum()
        };
        if score(&pts_l) < score(&pts_r) {
            HideCorner::BottomLeft
        } else {
            HideCorner::BottomRight
        }
    }

    /// `name#n` per monitor (n counts same-named monitors left to right), as `state.sh`.
    pub fn monitor_setup_keys(&self) -> Vec<String> {
        let mut seen: BTreeMap<String, u32> = BTreeMap::new();
        self.monitors
            .iter()
            .map(|m| {
                let c = seen.entry(m.info.name.clone()).or_insert(0);
                *c += 1;
                format!("{}#{}", m.info.name, c)
            })
            .collect()
    }

    /// Setup id: sorted monitor keys joined with `+`, non-alphanumerics replaced by `_`.
    pub fn setup_id(&self) -> String {
        let mut keys = self.monitor_setup_keys();
        keys.sort();
        keys.join("+")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '+' || c == '#' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }

    /// Rect workspaces on monitor `m` are laid out in: the visible frame, 1pt shorter (AeroSpace
    /// `layoutWorkspace`: macOS may refuse full width on the upper of two stacked monitors
    /// otherwise).
    pub fn workspace_rect(&self, m: usize) -> Rect {
        let mut r = self.monitors[m].visible_rect();
        r.height -= 1.0;
        r
    }

    pub fn monitor_points(&self) -> Vec<PointKey> {
        self.monitors
            .iter()
            .map(|m| point_key(&m.info.frame))
            .collect()
    }
}

pub(crate) fn direction_name(d: Direction) -> &'static str {
    match d {
        Direction::Left => "left",
        Direction::Right => "right",
        Direction::Up => "up",
        Direction::Down => "down",
    }
}
