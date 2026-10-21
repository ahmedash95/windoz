//! NSScreen → MonitorInfo and NSRunningApplication → AppInfo. Main thread for screens.

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSScreen, NSWorkspace};
use objc2_foundation::{ns_string, NSNumber, NSRect};
use windoz_types::{AppInfo, MonitorInfo, Rect};

use crate::geometry::appkit_rect_to_top_left;

fn rect(r: NSRect) -> Rect {
    Rect::new(r.origin.x, r.origin.y, r.size.width, r.size.height)
}

/// All screens in `NSScreen.screens` order, frames converted to top-left coordinates.
pub fn read_monitors(mtm: MainThreadMarker) -> Vec<MonitorInfo> {
    let screens = NSScreen::screens(mtm);
    let primary_height = screens
        .firstObject()
        .map(|s| s.frame().size.height)
        .unwrap_or(0.0);
    let mut out = Vec::with_capacity(screens.len());
    for (i, screen) in screens.iter().enumerate() {
        let display_id = screen
            .deviceDescription()
            .objectForKey(ns_string!("NSScreenNumber"))
            .and_then(|v| v.downcast::<NSNumber>().ok())
            .map(|n| n.unsignedIntValue())
            .unwrap_or(0);
        out.push(MonitorInfo {
            display_id,
            name: screen.localizedName().to_string(),
            appkit_screen_index: i as u32 + 1,
            frame: appkit_rect_to_top_left(rect(screen.frame()), primary_height),
            visible_frame: appkit_rect_to_top_left(rect(screen.visibleFrame()), primary_height),
            is_main: i == 0,
        });
    }
    out
}

const LOCK_SCREEN_BUNDLE_ID: &str = "com.apple.loginwindow";

/// Regular (Dock) apps other than ourselves and the lock screen.
pub fn is_manageable(app: &NSRunningApplication) -> bool {
    let pid = app.processIdentifier();
    if pid <= 0 || pid == std::process::id() as i32 {
        // AX requests to our own process deadlock.
        return false;
    }
    if app.isTerminated() {
        return false;
    }
    if app
        .bundleIdentifier()
        .is_some_and(|b| b.to_string() == LOCK_SCREEN_BUNDLE_ID)
    {
        return false;
    }
    app.activationPolicy() == NSApplicationActivationPolicy::Regular
}

pub fn app_info(app: &NSRunningApplication) -> AppInfo {
    AppInfo {
        pid: app.processIdentifier(),
        bundle_id: app.bundleIdentifier().map(|s| s.to_string()),
        name: app
            .localizedName()
            .map(|s| s.to_string())
            .unwrap_or_default(),
        exec_path: app
            .executableURL()
            .and_then(|u| u.path())
            .map(|p| p.to_string()),
        bundle_path: app
            .bundleURL()
            .and_then(|u| u.path())
            .map(|p| p.to_string()),
        is_hidden: app.isHidden(),
    }
}

pub fn running_manageable_apps() -> Vec<Retained<NSRunningApplication>> {
    NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|a| is_manageable(a))
        .collect()
}

pub fn frontmost_pid() -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|a| a.processIdentifier())
}
