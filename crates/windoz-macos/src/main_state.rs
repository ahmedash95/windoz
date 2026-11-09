//! Main-thread state: NSWorkspace / NSScreen notifications, NSEvent mouse monitors, Carbon
//! hotkeys. Everything here runs on the main thread.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplicationDidChangeScreenParametersNotification, NSEvent, NSEventMask, NSRunningApplication,
    NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification, NSWorkspaceApplicationKey,
    NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidHideApplicationNotification,
    NSWorkspaceDidLaunchApplicationNotification, NSWorkspaceDidTerminateApplicationNotification,
    NSWorkspaceDidUnhideApplicationNotification, NSWorkspaceDidWakeNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSNotificationName,
    NSObjectProtocol, NSString,
};
use windoz_types::{Hotkey, HotkeyId, MonitorInfo, PlatformEvent};

use crate::hotkeys::Hotkeys;
use crate::mainq;
use crate::monitors;
use crate::platform;
use crate::shared::{AppCmd, Shared};

const MONITORS_DEBOUNCE: Duration = Duration::from_millis(300);
const MOUSE_MOVE_THROTTLE: Duration = Duration::from_millis(50);

type Token = Retained<ProtocolObject<dyn NSObjectProtocol>>;

pub struct MainState {
    pub shared: Arc<Shared>,
    tokens: Vec<(Retained<NSNotificationCenter>, Token)>,
    mouse_up: Option<Retained<AnyObject>>,
    mouse_move: Option<Retained<AnyObject>>,
    last_move: Option<Instant>,
    monitors_generation: u64,
    last_monitors: Vec<MonitorInfo>,
    pub hotkeys: Hotkeys,
}

thread_local! {
    static MAIN: RefCell<Option<MainState>> = const { RefCell::new(None) };
}

pub fn with_main<R>(f: impl FnOnce(&mut MainState) -> R) -> Option<R> {
    MAIN.with(|cell| match cell.try_borrow_mut() {
        Ok(mut g) => g.as_mut().map(f),
        Err(_) => {
            tracing::warn!("re-entrant main-state access");
            None
        }
    })
}

fn app_from(n: &NSNotification) -> Option<Retained<NSRunningApplication>> {
    let info = n.userInfo()?;
    // SAFETY: reading an immutable AppKit constant.
    let key = unsafe { NSWorkspaceApplicationKey };
    let obj = info.objectForKey(key)?;
    obj.downcast::<NSRunningApplication>().ok()
}

/// Install observers and monitors. Must run on the main thread.
pub fn install(shared: Arc<Shared>, mtm: MainThreadMarker, initial_monitors: Vec<MonitorInfo>) {
    let mut st = MainState {
        shared: shared.clone(),
        tokens: Vec::new(),
        mouse_up: None,
        mouse_move: None,
        last_move: None,
        monitors_generation: 0,
        last_monitors: initial_monitors,
        hotkeys: Hotkeys::default(),
    };
    let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();
    let default_center = NSNotificationCenter::defaultCenter();
    let distributed_center: Retained<NSNotificationCenter> =
        Retained::into_super(NSDistributedNotificationCenter::defaultCenter());

    let mut observe = |center: &Retained<NSNotificationCenter>,
                       name: &NSNotificationName,
                       handler: Box<dyn Fn(&NSNotification) + 'static>| {
        let block = RcBlock::new(move |n: NonNull<NSNotification>| {
            // SAFETY: AppKit passes a live notification.
            let n = unsafe { n.as_ref() };
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(n)));
            if r.is_err() {
                tracing::error!("panic in notification handler");
            }
        });
        // SAFETY: queue None = delivered synchronously on the posting (main) thread.
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
        };
        st.tokens.push((center.clone(), token));
    };

    // SAFETY (all `unsafe { NS... }` below): reading immutable AppKit notification-name constants.
    let s = shared.clone();
    observe(
        &ws_center,
        unsafe { NSWorkspaceDidLaunchApplicationNotification },
        Box::new(move |n| {
            let Some(app) = app_from(n) else { return };
            if !monitors::is_manageable(&app) {
                return;
            }
            let info = monitors::app_info(&app);
            tracing::debug!(pid = info.pid, name = %info.name, "app launched");
            if !crate::shared::lock(&s.apps).contains_key(&info.pid) {
                s.send(PlatformEvent::AppLaunched(info));
                platform::track_app(&s, app, Some(AppCmd::Scan { reply: None }));
            }
        }),
    );
    let s = shared.clone();
    observe(
        &ws_center,
        unsafe { NSWorkspaceDidTerminateApplicationNotification },
        Box::new(move |n| {
            let Some(app) = app_from(n) else { return };
            let pid = app.processIdentifier();
            if crate::shared::lock(&s.apps).contains_key(&pid) {
                tracing::debug!(pid, "app terminated");
                platform::untrack_app(&s, pid, true);
            }
        }),
    );
    let s = shared.clone();
    observe(
        &ws_center,
        unsafe { NSWorkspaceDidActivateApplicationNotification },
        Box::new(move |n| {
            let Some(app) = app_from(n) else { return };
            let pid = app.processIdentifier();
            s.frontmost_pid.store(pid, Ordering::Relaxed);
            s.send(PlatformEvent::AppActivated { pid });
            let tracked = crate::shared::lock(&s.apps).contains_key(&pid);
            if !tracked && monitors::is_manageable(&app) {
                // Apps that became regular after launch, or whose launch we missed.
                s.send(PlatformEvent::AppLaunched(monitors::app_info(&app)));
                platform::track_app(&s, app, Some(AppCmd::QueryFocus));
            } else if tracked {
                s.send_to_app(pid, AppCmd::QueryFocus);
            } else {
                s.focus_changed(None, Some(pid));
            }
            s.poke_on_screen();
        }),
    );
    let s = shared.clone();
    observe(
        &ws_center,
        unsafe { NSWorkspaceDidHideApplicationNotification },
        Box::new(move |n| {
            let Some(app) = app_from(n) else { return };
            let pid = app.processIdentifier();
            if crate::shared::lock(&s.apps).contains_key(&pid) {
                s.send(PlatformEvent::AppHidden { pid });
            }
            s.poke_on_screen();
        }),
    );
    let s = shared.clone();
    observe(
        &ws_center,
        unsafe { NSWorkspaceDidUnhideApplicationNotification },
        Box::new(move |n| {
            let Some(app) = app_from(n) else { return };
            let pid = app.processIdentifier();
            if crate::shared::lock(&s.apps).contains_key(&pid) {
                s.send(PlatformEvent::AppShown { pid });
                // AXWindows is empty while an app is hidden: windows of apps that were hidden
                // at startup only become discoverable now.
                s.send_to_app(pid, AppCmd::Scan { reply: None });
            }
            s.poke_on_screen();
        }),
    );
    let s = shared.clone();
    observe(
        &ws_center,
        unsafe { NSWorkspaceActiveSpaceDidChangeNotification },
        Box::new(move |_| {
            let front = s.frontmost_pid.load(Ordering::Relaxed);
            if front > 0 {
                s.send_to_app(front, AppCmd::QueryFocus);
            }
            s.poke_on_screen();
        }),
    );
    let s = shared.clone();
    observe(
        &ws_center,
        unsafe { NSWorkspaceWillSleepNotification },
        Box::new(move |_| s.send(PlatformEvent::SystemWillSleep)),
    );
    let s = shared.clone();
    observe(
        &ws_center,
        unsafe { NSWorkspaceDidWakeNotification },
        // The core answers with `Effect::Resync`; starting one here too ran two resyncs at once.
        Box::new(move |_| s.send(PlatformEvent::SystemDidWake)),
    );
    observe(
        &default_center,
        unsafe { NSApplicationDidChangeScreenParametersNotification },
        Box::new(move |_| schedule_monitors_check()),
    );
    // Locking and unlocking the screen may repair broken Accessibility (see
    // `PlatformEvent::AccessibilityBroken`); check again then, but only while it's broken.
    let s = shared.clone();
    observe(
        &distributed_center,
        &NSString::from_str("com.apple.screenIsUnlocked"),
        Box::new(move |_| {
            if s.accessibility_broken.load(Ordering::Relaxed) {
                tracing::info!("screen unlocked: checking macOS Accessibility again");
                platform::spawn_resync(&s);
            }
        }),
    );

    // Left mouse up ends drags. Global monitors don't see events aimed at our own windows,
    // which is fine: we never manage those.
    let s = shared.clone();
    let block = RcBlock::new(move |_e: NonNull<NSEvent>| {
        let position = crate::mouse_position();
        s.send(PlatformEvent::MouseUp { position });
        if s.deferred_windows.swap(false, Ordering::Relaxed) {
            platform::rescan_all(&s);
        }
    });
    st.mouse_up =
        NSEvent::addGlobalMonitorForEventsMatchingMask_handler(NSEventMask::LeftMouseUp, &block);
    if st.mouse_up.is_none() {
        tracing::warn!("could not install the global mouse-up monitor");
    }
    let _ = mtm;

    MAIN.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            if let Some(old) = g.take() {
                old.teardown();
            }
            *g = Some(st);
        }
    });
}

/// Remove all observers, monitors and hotkeys. Main thread.
pub fn uninstall() {
    let st = MAIN.with(|cell| cell.try_borrow_mut().ok().and_then(|mut g| g.take()));
    if let Some(st) = st {
        st.teardown();
    }
}

impl MainState {
    fn teardown(mut self) {
        for (center, token) in self.tokens.drain(..) {
            // SAFETY: token came from addObserverForName on this center.
            unsafe { center.removeObserver(token.as_ref()) };
        }
        for m in [self.mouse_up.take(), self.mouse_move.take()]
            .into_iter()
            .flatten()
        {
            // SAFETY: m came from addGlobalMonitorForEventsMatchingMask.
            unsafe { NSEvent::removeMonitor(&m) };
        }
        self.hotkeys.uninstall();
    }

    pub fn set_mouse_move_tracking(&mut self, enabled: bool) {
        if enabled == self.mouse_move.is_some() {
            return;
        }
        if let Some(m) = self.mouse_move.take() {
            // SAFETY: m came from addGlobalMonitorForEventsMatchingMask.
            unsafe { NSEvent::removeMonitor(&m) };
            return;
        }
        let block = RcBlock::new(move |_e: NonNull<NSEvent>| {
            with_main(|m| {
                let now = Instant::now();
                if m.last_move
                    .is_some_and(|t| now.duration_since(t) < MOUSE_MOVE_THROTTLE)
                {
                    return;
                }
                m.last_move = Some(now);
                m.shared.send(PlatformEvent::MouseMoved {
                    position: crate::mouse_position(),
                });
            });
        });
        self.mouse_move = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
            NSEventMask::MouseMoved | NSEventMask::LeftMouseDragged,
            &block,
        );
        if self.mouse_move.is_none() {
            tracing::warn!("could not install the global mouse-moved monitor");
        }
    }

    pub fn register_hotkeys(&mut self, list: &[(HotkeyId, Hotkey)]) {
        self.hotkeys.replace(list);
    }
}

/// Debounce screen-parameter changes: displays reconfigure in bursts.
fn schedule_monitors_check() {
    let Some(generation) = with_main(|m| {
        m.monitors_generation += 1;
        m.monitors_generation
    }) else {
        return;
    };
    mainq::run_on_main_after(MONITORS_DEBOUNCE, move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        with_main(|m| {
            if m.monitors_generation != generation {
                return;
            }
            let monitors = monitors::read_monitors(mtm);
            if monitors != m.last_monitors {
                m.last_monitors = monitors.clone();
                tracing::debug!(count = monitors.len(), "monitors changed");
                m.shared.send(PlatformEvent::MonitorsChanged(monitors));
                m.shared.poke_on_screen();
            }
        });
    });
}
