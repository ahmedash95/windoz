//! macOS platform layer: Accessibility, CGWindowList, NSWorkspace, NSScreen, Carbon hotkeys,
//! mouse, CoreAudio volume, SMAppService.
//!
//! The public API below is a CONTRACT (lead-owned) used by windoz-app. The macOS agent
//! implements it and may ADD items; changing existing signatures needs coordination.
//!
//! Threading (see PLAN.md §1):
//! - `Platform::start` must be called on the main thread, after NSApplication exists (GPUI's
//!   `Application::run` callback). NSWorkspace/NSScreen notifications and Carbon hotkeys live
//!   on the main run loop.
//! - One thread per app with its own CFRunLoop owns that app's AXUIElements + AXObserver.
//!   AX calls use `AXUIElementSetMessagingTimeout` so a hung app can't block anything else.
//! - `Platform` is `Send + Sync + Clone`; `apply` may be called from the core thread.
//!
//! Window heuristics and several AX workarounds are ported from AeroSpace
//! (https://github.com/nikitabobko/AeroSpace, MIT, Copyright (c) 2023 Nikita Bobko); see the
//! `// Ported from AeroSpace` comments.

mod app_thread;
mod ax;
mod cgwindows;
pub mod classify;
pub mod drag_icon;
mod effects;
mod ffi;
pub mod geometry;
mod hotkeys;
mod main_state;
mod mainq;
mod monitors;
mod platform;
mod shared;
mod status_item_impl;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::Sender;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy,
    NSRunningApplication, NSWorkspace,
};
use objc2_application_services::{kAXTrustedCheckOptionPrompt, AXIsProcessTrustedWithOptions};
use objc2_core_foundation::{CFBoolean, CFDictionary};
use objc2_core_graphics::{
    CGAssociateMouseAndMouseCursorPosition, CGEvent, CGWarpMouseCursorPosition,
};
use objc2_foundation::{ns_string, NSURL};
use windoz_types::{Effect, Pid, PlatformEvent, PlatformQuery, Point, Rect, WindowId};

use crate::shared::{lock, AppCmd, Shared};

/// Helpers for hopping onto the main thread (libdispatch main queue).
pub mod main_thread {
    pub use crate::mainq::{is_main_thread, run_on_main, run_on_main_after, run_on_main_sync};
}

const _: () = {
    const fn assert_send_sync_clone<T: Send + Sync + Clone>() {}
    assert_send_sync_clone::<Platform>();
};

#[derive(Clone)]
pub struct Platform {
    shared: Arc<Shared>,
}

struct Query;

static QUERY: Query = Query;

impl PlatformQuery for Query {
    fn mouse_position(&self) -> Point {
        mouse_position()
    }

    fn volume(&self) -> (u8, bool) {
        match effects::read_volume() {
            Some((v, muted)) => ((v * 100.0).round().clamp(0.0, 100.0) as u8, muted),
            None => (0, false),
        }
    }
}

impl Platform {
    /// Start observing. Sends an initial `PlatformEvent::Snapshot`, then incremental events.
    /// Precondition: Accessibility is trusted (`is_trusted(false)`).
    pub fn start(events: Sender<PlatformEvent>) -> Platform {
        let shared = Arc::new(Shared::new(events));
        // Global default for this process; every element also gets its own timeout.
        ax::AxElement::system_wide().set_messaging_timeout(app_thread::AX_TIMEOUT_SECS);
        platform::spawn_on_screen_debouncer(&shared);

        let s = shared.clone();
        let ms = mainq::run_on_main_sync(Duration::from_secs(5), move || {
            let mtm = MainThreadMarker::new()?;
            let ms = platform::main_snapshot(mtm);
            main_state::install(s, mtm, ms.monitors.clone());
            Some(ms)
        })
        .flatten();

        let s = shared.clone();
        let r = std::thread::Builder::new()
            .name("windoz-snapshot".into())
            .spawn(move || match ms {
                Some(ms) => platform::sync_and_snapshot(&s, ms),
                None => {
                    tracing::error!(
                        "Platform::start: main thread unavailable; retrying via resync"
                    );
                    platform::resync_blocking(&s);
                }
            });
        if let Err(e) = r {
            tracing::error!("failed to spawn snapshot thread: {e}");
        }
        Platform { shared }
    }

    /// Execute effects in order. Frame writes are batched per app and run on that app's thread.
    /// Hotkey registration / mouse warping hop to the main thread as needed.
    pub fn apply(&self, effects: Vec<Effect>) {
        if self.shared.stopped.load(Ordering::Relaxed) {
            return;
        }
        // Consecutive SetFrames are grouped per app; any other effect flushes the batch first
        // so ordering is preserved.
        let mut batch: Vec<(Pid, Vec<(WindowId, Rect)>)> = Vec::new();
        let mut index: HashMap<Pid, usize> = HashMap::new();
        for effect in effects {
            if let Effect::SetFrame { id, frame } = effect {
                match self.shared.owner_of(id) {
                    Some(pid) => {
                        let i = *index.entry(pid).or_insert_with(|| {
                            batch.push((pid, Vec::new()));
                            batch.len() - 1
                        });
                        batch[i].1.push((id, frame));
                    }
                    None => tracing::debug!(id, "SetFrame for unknown window"),
                }
                continue;
            }
            self.flush_frames(&mut batch, &mut index);
            self.apply_one(effect);
        }
        self.flush_frames(&mut batch, &mut index);
    }

    fn flush_frames(
        &self,
        batch: &mut Vec<(Pid, Vec<(WindowId, Rect)>)>,
        index: &mut HashMap<Pid, usize>,
    ) {
        for (pid, frames) in batch.drain(..) {
            self.shared.send_to_app(pid, AppCmd::SetFrames(frames));
        }
        index.clear();
    }

    #[allow(deprecated)]
    fn apply_one(&self, effect: Effect) {
        let shared = &self.shared;
        match effect {
            Effect::SetFrame { id, frame } => {
                shared.send_to_window_owner(id, || AppCmd::SetFrames(vec![(id, frame)]))
            }
            Effect::FocusWindow { id } => shared.send_to_window_owner(id, || AppCmd::Focus(id)),
            Effect::RaiseWindow { id } => shared.send_to_window_owner(id, || AppCmd::Raise(id)),
            Effect::CloseWindow { id } => shared.send_to_window_owner(id, || AppCmd::Close(id)),
            Effect::MinimizeWindow { id } => {
                shared.send_to_window_owner(id, || AppCmd::Minimize(id))
            }
            Effect::SetNativeFullscreen { id, fullscreen } => {
                shared.send_to_window_owner(id, || AppCmd::SetFullscreen(id, fullscreen))
            }
            Effect::FocusApp { pid } => match running_app(pid) {
                Some(app) => {
                    app.activateWithOptions(
                        NSApplicationActivationOptions::ActivateIgnoringOtherApps,
                    );
                }
                None => tracing::debug!(pid, "FocusApp: no such app"),
            },
            Effect::QuitApp { pid } => match running_app(pid) {
                Some(app) => {
                    app.terminate();
                }
                None => tracing::debug!(pid, "QuitApp: no such app"),
            },
            Effect::UnhideApp { pid } => match running_app(pid) {
                Some(app) => {
                    app.unhide();
                }
                None => tracing::debug!(pid, "UnhideApp: no such app"),
            },
            Effect::WarpMouse { position } => on_main(move || warp_mouse(position)),
            Effect::RegisterHotkeys(list) => on_main(move || {
                main_state::with_main(|m| m.register_hotkeys(&list));
            }),
            Effect::SetMouseMoveTracking(enabled) => on_main(move || {
                main_state::with_main(|m| m.set_mouse_move_tracking(enabled));
            }),
            Effect::Exec { argv, env } => effects::exec(&argv, &env),
            Effect::Volume(action) => effects::apply_volume(&action),
            Effect::SetStartAtLogin(enabled) => effects::set_start_at_login(enabled),
            Effect::Resync => platform::spawn_resync(shared),
        }
    }

    /// Thread-safe synchronous queries.
    pub fn query(&self) -> &(dyn PlatformQuery + Send + Sync) {
        &QUERY
    }

    /// Human-readable AX attribute dump for one window (role, subrole, buttons, title, frame,
    /// classification reasoning) for the debug-windows viewer.
    pub fn debug_window(&self, id: u32) -> String {
        let Some(pid) = self.shared.owner_of(id) else {
            return format!("window {id} is not known to windoz");
        };
        let (tx, rx) = crossbeam_channel::bounded(1);
        if !self.shared.send_to_app(pid, AppCmd::Debug(id, tx)) {
            return format!("window {id}: app {pid} is no longer tracked");
        }
        rx.recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|_| format!("window {id}: app {pid} did not answer (hung?)"))
    }

    /// Stop observers and threads.
    pub fn stop(&self) {
        if self.shared.stopped.swap(true, Ordering::Relaxed) {
            return;
        }
        let handles: Vec<_> = lock(&self.shared.apps).drain().map(|(_, h)| h).collect();
        for h in &handles {
            h.send(AppCmd::Stop);
        }
        *lock(&self.shared.onscreen_tx) = None;
        on_main(main_state::uninstall);
        // Give app threads a moment to unwind; a hung app can't hold us up for long because
        // every AX call has a 1s timeout. Threads still busy after the deadline are detached.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        for mut h in handles {
            if let Some(t) = h.thread.take() {
                while !t.is_finished() && std::time::Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
                if t.is_finished() {
                    let _ = t.join();
                }
            }
        }
    }
}

fn on_main<F: FnOnce() + Send + 'static>(f: F) {
    if mainq::is_main_thread() {
        f();
    } else {
        mainq::run_on_main(f);
    }
}

fn running_app(pid: Pid) -> Option<objc2::rc::Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
}

fn warp_mouse(p: Point) {
    let pt = objc2_core_foundation::CGPoint { x: p.x, y: p.y };
    let e = CGWarpMouseCursorPosition(pt);
    if e.0 != 0 {
        tracing::warn!(err = e.0, "CGWarpMouseCursorPosition failed");
    }
    // Warping leaves the hardware mouse disassociated from the cursor for ~250ms; re-associate
    // immediately so the next mouse movement isn't swallowed.
    let _ = CGAssociateMouseAndMouseCursorPosition(true);
}

/// `AXIsProcessTrustedWithOptions`; `prompt` shows the system permission dialog.
pub fn is_trusted(prompt: bool) -> bool {
    // SAFETY: reading an immutable HIServices constant.
    let key = unsafe { kAXTrustedCheckOptionPrompt };
    let dict = CFDictionary::from_slices(&[key], &[CFBoolean::new(prompt)]);
    // SAFETY: valid options dictionary.
    unsafe { AXIsProcessTrustedWithOptions(Some(dict.as_opaque())) }
}

/// Whether windoz is registered as a login item (`SMAppService.mainApp` is enabled).
pub fn start_at_login_enabled() -> bool {
    effects::start_at_login_enabled()
}

/// Register or unregister windoz as a login item right away.
pub fn set_start_at_login(enabled: bool) {
    effects::set_start_at_login(enabled)
}

/// Open System Settings → Privacy & Security → Accessibility.
pub fn open_accessibility_settings() {
    let url = NSURL::URLWithString(ns_string!(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
    ));
    match url {
        Some(url) => {
            if !NSWorkspace::sharedWorkspace().openURL(&url) {
                tracing::warn!("could not open Accessibility settings");
            }
        }
        None => tracing::warn!("invalid Accessibility settings URL"),
    }
}

/// Current mouse location in top-left global coordinates.
pub fn mouse_position() -> Point {
    match CGEvent::new(None) {
        Some(ev) => {
            let p = CGEvent::location(Some(&ev));
            Point { x: p.x, y: p.y }
        }
        None => Point::default(),
    }
}

/// Make the process an accessory app (no Dock icon). Main thread.
pub fn set_accessory_activation_policy() {
    match MainThreadMarker::new() {
        Some(mtm) => {
            NSApplication::sharedApplication(mtm)
                .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        }
        None => {
            tracing::error!("set_accessory_activation_policy must be called on the main thread")
        }
    }
}

pub mod status_item {
    //! NSStatusItem + NSMenu for the menu bar. Main thread only.

    use objc2::MainThreadMarker;

    /// Menu actions reported back to the app.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum MenuAction {
        ToggleEnabled,
        ReloadConfig,
        OpenConfig,
        OpenLogs,
        ShowDebugWindows,
        Quit,
        /// "Launch at login" was clicked; the checkmark shows the current state.
        ToggleLaunchAtLogin,
        /// A workspace was picked from the menu's workspace list.
        FocusWorkspace(String),
    }

    /// One workspace shown in the menu-bar title and the menu's workspace list.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct WorkspaceEntry {
        pub name: String,
        pub focused: bool,
        /// Shown on a monitor (several can be in a multi-monitor setup).
        pub visible: bool,
        pub window_count: usize,
    }

    pub struct StatusItem {
        inner: Option<crate::status_item_impl::Inner>,
    }

    impl StatusItem {
        /// `on_action` is invoked on the main thread.
        pub fn new(on_action: Box<dyn Fn(MenuAction) + 'static>) -> StatusItem {
            match MainThreadMarker::new() {
                Some(mtm) => StatusItem {
                    inner: Some(crate::status_item_impl::Inner::new(mtm, on_action)),
                },
                None => {
                    tracing::error!("StatusItem::new must be called on the main thread");
                    StatusItem { inner: None }
                }
            }
        }
        /// Title shown in the menu bar, e.g. `1` or `1 [service]`; `enabled` drives the menu
        /// item label.
        pub fn set_status(&self, title: &str, enabled: bool) {
            if let Some(inner) = &self.inner {
                inner.set_status(title, enabled);
            }
        }

        /// Show `entries` in the menu bar (focused one bold, ones visible on another monitor in
        /// the normal color, the rest dimmed) and as a clickable list at the top of the menu.
        /// `mode` is appended when it isn't the main mode. Empty `entries` shows `windoz`.
        pub fn set_workspaces(
            &self,
            entries: &[WorkspaceEntry],
            mode: Option<&str>,
            enabled: bool,
        ) {
            if let Some(inner) = &self.inner {
                inner.set_workspaces(entries, mode, enabled);
            }
        }

        /// Fire the menu item at `index` as if clicked (separators count). For smoke tests.
        #[doc(hidden)]
        pub fn perform_menu_item(&self, index: isize) {
            if let Some(inner) = &self.inner {
                inner.perform_item(index);
            }
        }
    }
}

#[cfg(test)]
mod live_tests {
    //! Read-only calls against the real system (no windows touched).

    #[test]
    fn trusted_check_does_not_prompt_or_crash() {
        let _ = super::is_trusted(false);
    }

    #[test]
    fn mouse_position_is_finite() {
        let p = super::mouse_position();
        assert!(p.x.is_finite() && p.y.is_finite());
    }

    #[test]
    fn on_screen_list_is_readable() {
        let _ = super::cgwindows::on_screen_layer0();
    }

    #[test]
    fn query_volume_in_range() {
        use windoz_types::PlatformQuery;
        let (v, _) = super::QUERY.volume();
        assert!(v <= 100);
    }
}
