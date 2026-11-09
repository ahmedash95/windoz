//! CGWindowList queries: on-screen state and window layer. Thread-safe.

use std::collections::HashSet;

use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType,
};
use objc2_core_graphics::{
    kCGWindowIsOnscreen, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
    CGWindowListCopyWindowInfo, CGWindowListOption,
};
use windoz_types::{Pid, WindowId};

/// One CGWindowList entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CgWindow {
    pub id: WindowId,
    pub pid: Pid,
    pub layer: i64,
    pub is_on_screen: bool,
}

fn number(dict: &CFDictionary<CFString, CFType>, key: &CFString) -> Option<i64> {
    dict.get(key)?.downcast::<CFNumber>().ok()?.as_i64()
}

fn list(option: CGWindowListOption, relative_to: WindowId) -> Vec<CgWindow> {
    let Some(arr) = CGWindowListCopyWindowInfo(option, relative_to) else {
        return Vec::new();
    };
    // SAFETY: CGWindowListCopyWindowInfo returns an array of CFDictionary<CFString, CFType>.
    let arr: CFRetained<CFArray<CFDictionary<CFString, CFType>>> =
        unsafe { CFRetained::cast_unchecked(arr) };
    // SAFETY: the kCGWindow* keys are valid static CFStrings.
    let (k_num, k_layer, k_pid, k_onscreen) = unsafe {
        (
            kCGWindowNumber,
            kCGWindowLayer,
            kCGWindowOwnerPID,
            kCGWindowIsOnscreen,
        )
    };
    let mut out = Vec::with_capacity(arr.len());
    for i in 0..arr.len() {
        let Some(dict) = arr.get(i) else { continue };
        let Some(id) = number(&dict, k_num) else {
            continue;
        };
        let on_screen = dict
            .get(k_onscreen)
            .and_then(|v| v.downcast::<CFBoolean>().ok())
            .map(|b| b.as_bool())
            .unwrap_or(false);
        out.push(CgWindow {
            id: id as WindowId,
            pid: number(&dict, k_pid).unwrap_or(0) as Pid,
            layer: number(&dict, k_layer).unwrap_or(0),
            is_on_screen: on_screen,
        });
    }
    out
}

/// Windows at layer 0 that are on screen right now
/// (`OnScreenOnly | ExcludeDesktopElements`). Excludes inactive native tabs, windows on other
/// Spaces, minimized windows, and windows of hidden apps.
pub fn on_screen_layer0() -> HashSet<WindowId> {
    list(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        0,
    )
    .into_iter()
    .filter(|w| w.layer == 0)
    .map(|w| w.id)
    .collect()
}

/// `kCGWindowLayer` of one window, even when it is off screen.
pub fn window_layer(id: WindowId) -> Option<i64> {
    list(CGWindowListOption::OptionIncludingWindow, id)
        .into_iter()
        .find(|w| w.id == id)
        .map(|w| w.layer)
}

/// The WindowServer still has this window (closed windows disappear from it). Unlike AX, this
/// never waits on the app.
pub fn exists(id: WindowId) -> bool {
    window_layer(id).is_some()
}

/// `kCGWindowIsOnscreen` of one window, layer 0 only (same rule as `on_screen_layer0`).
pub fn is_on_screen(id: WindowId) -> bool {
    list(CGWindowListOption::OptionIncludingWindow, id)
        .into_iter()
        .find(|w| w.id == id)
        .is_some_and(|w| w.is_on_screen && w.layer == 0)
}
