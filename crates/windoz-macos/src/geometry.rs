//! Pure coordinate helpers. AppKit (NSScreen, NSEvent) uses a bottom-left origin with y growing
//! upward, anchored at the primary screen (`NSScreen.screens[0]`). Accessibility and CoreGraphics
//! use a top-left origin with y growing downward, anchored at the same screen. windoz uses the
//! latter everywhere, so we convert once here.

use windoz_types::{MonitorInfo, Point, Rect};

/// Converts an AppKit (bottom-left origin) rect to top-left global coordinates.
/// `primary_height` is `NSScreen.screens[0].frame.size.height`.
pub fn appkit_rect_to_top_left(r: Rect, primary_height: f64) -> Rect {
    Rect::new(r.x, primary_height - (r.y + r.height), r.width, r.height)
}

/// Converts an AppKit point (bottom-left origin) to top-left global coordinates.
pub fn appkit_point_to_top_left(p: Point, primary_height: f64) -> Point {
    Point {
        x: p.x,
        y: primary_height - p.y,
    }
}

/// Converts a top-left global point to AppKit (bottom-left) coordinates.
pub fn top_left_point_to_appkit(p: Point, primary_height: f64) -> Point {
    Point {
        x: p.x,
        y: primary_height - p.y,
    }
}

/// Monitors in `%{monitor-id}` order: left to right by frame origin x, then top to bottom by y.
/// Ported from AeroSpace (MIT), Sources/AppBundle/model/Monitor.swift (`sortedMonitors`).
pub fn sort_monitors(monitors: &mut [MonitorInfo]) {
    monitors.sort_by(|a, b| {
        a.frame
            .x
            .total_cmp(&b.frame.x)
            .then(a.frame.y.total_cmp(&b.frame.y))
    });
}

/// Approximate equality used to skip no-op frame writes (AX reports fractional values).
pub fn frame_unchanged(current: Rect, target: Rect) -> bool {
    current.approx_eq(&target, 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(id: u32, frame: Rect) -> MonitorInfo {
        MonitorInfo {
            display_id: id,
            name: format!("m{id}"),
            appkit_screen_index: id,
            frame,
            visible_frame: frame,
            is_main: id == 1,
        }
    }

    #[test]
    fn primary_screen_maps_to_origin() {
        // 1512x982 MacBook screen, AppKit origin bottom-left.
        let r = appkit_rect_to_top_left(Rect::new(0.0, 0.0, 1512.0, 982.0), 982.0);
        assert_eq!(r, Rect::new(0.0, 0.0, 1512.0, 982.0));
    }

    #[test]
    fn visible_frame_excludes_menu_bar_at_top() {
        // AppKit visibleFrame: menu bar (33pt) cut from the top, Dock hidden.
        let r = appkit_rect_to_top_left(Rect::new(0.0, 0.0, 1512.0, 949.0), 982.0);
        assert_eq!(r, Rect::new(0.0, 33.0, 1512.0, 949.0));
    }

    #[test]
    fn external_monitor_above_primary() {
        // 2560x1440 screen placed above the primary, AppKit y = 982.
        let r = appkit_rect_to_top_left(Rect::new(-500.0, 982.0, 2560.0, 1440.0), 982.0);
        assert_eq!(r, Rect::new(-500.0, -1440.0, 2560.0, 1440.0));
    }

    #[test]
    fn external_monitor_below_primary() {
        let r = appkit_rect_to_top_left(Rect::new(0.0, -1080.0, 1920.0, 1080.0), 982.0);
        assert_eq!(r, Rect::new(0.0, 982.0, 1920.0, 1080.0));
    }

    #[test]
    fn point_round_trip() {
        let p = Point { x: 10.0, y: 900.0 };
        let tl = appkit_point_to_top_left(p, 982.0);
        assert_eq!(tl, Point { x: 10.0, y: 82.0 });
        assert_eq!(top_left_point_to_appkit(tl, 982.0), p);
    }

    #[test]
    fn monitors_sorted_left_to_right_then_top_to_bottom() {
        let mut ms = vec![
            mon(1, Rect::new(0.0, 0.0, 1512.0, 982.0)),
            mon(2, Rect::new(-1920.0, 0.0, 1920.0, 1080.0)),
            mon(3, Rect::new(1512.0, 500.0, 1920.0, 1080.0)),
            mon(4, Rect::new(1512.0, -580.0, 1920.0, 1080.0)),
        ];
        sort_monitors(&mut ms);
        let ids: Vec<u32> = ms.iter().map(|m| m.display_id).collect();
        assert_eq!(ids, vec![2, 1, 4, 3]);
    }

    #[test]
    fn frame_unchanged_tolerates_subpoint_noise() {
        let a = Rect::new(10.0, 20.0, 300.0, 400.0);
        assert!(frame_unchanged(a, Rect::new(10.3, 19.8, 300.0, 400.4)));
        assert!(!frame_unchanged(a, Rect::new(11.0, 20.0, 300.0, 400.0)));
    }
}
