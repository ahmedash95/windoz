//! One thread per application. It owns the app's AXUIElements and AXObserver, runs its own
//! CFRunLoop, executes `AppCmd`s and turns AX notifications into `PlatformEvent`s.
//!
//! Window bookkeeping, frame writing and focusing are ported from AeroSpace (MIT),
//! Sources/AppBundle/tree/MacApp.swift.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::NonNull;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSEvent, NSRunningApplication,
};
use objc2_application_services::{AXError, AXObserver, AXUIElement};
use objc2_core_foundation::{
    kCFRunLoopDefaultMode, CFRetained, CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext, CFString,
};
use windoz_types::{Pid, PlatformEvent, Point, Rect, WindowId, WindowInfo, WindowKind};

use crate::ax::{cfstr, describe_value, names, AxElement, AxErr};
use crate::cgwindows;
use crate::classify::{
    classify, ActivationPolicy, AxWindowAttrs, ButtonAttrs, ClassifyInput, WindowLevel,
};
use crate::geometry::frame_unchanged;
use crate::shared::{AppCmd, AppHandle, AppScan, Shared, Waker};

/// Per-call AX messaging timeout, so a hung app only stalls its own thread.
pub const AX_TIMEOUT_SECS: f32 = 1.0;
/// Frame-change notifications are coalesced for this long.
const FRAME_COALESCE: Duration = Duration::from_millis(30);
const OBSERVER_RETRY_FAST: Duration = Duration::from_millis(250);
const OBSERVER_RETRY_SLOW: Duration = Duration::from_secs(5);
const OBSERVER_MAX_ATTEMPTS: u32 = 40;
/// First re-check of a window whose AX element stopped working while the WindowServer still
/// has it; doubles up to `SUSPECT_RECHECK_MAX`.
const SUSPECT_RECHECK: Duration = Duration::from_millis(250);
const SUSPECT_RECHECK_MAX: Duration = Duration::from_secs(5);

const APP_NOTIFICATIONS: &[&str] = &[
    names::WINDOW_CREATED,
    names::FOCUSED_WINDOW_CHANGED,
    names::MAIN_WINDOW_CHANGED,
    names::APPLICATION_HIDDEN,
    names::APPLICATION_SHOWN,
];

const WINDOW_NOTIFICATIONS: &[&str] = &[
    names::UI_ELEMENT_DESTROYED,
    names::MOVED,
    names::RESIZED,
    names::MINIATURIZED,
    names::DEMINIATURIZED,
    names::TITLE_CHANGED,
];

pub fn left_mouse_down() -> bool {
    NSEvent::pressedMouseButtons() & 1 != 0
}

/// Spawn the AX thread for `ns_app` and queue `initial` on it.
pub fn spawn(
    shared: Arc<Shared>,
    ns_app: Retained<NSRunningApplication>,
    initial: Option<AppCmd>,
) -> Option<AppHandle> {
    let pid = ns_app.processIdentifier();
    let bundle_id = ns_app.bundleIdentifier().map(|s| s.to_string());
    let policy = match ns_app.activationPolicy() {
        NSApplicationActivationPolicy::Regular => ActivationPolicy::Regular,
        NSApplicationActivationPolicy::Accessory => ActivationPolicy::Accessory,
        _ => ActivationPolicy::Prohibited,
    };
    let (tx, rx) = crossbeam_channel::unbounded();
    let (wtx, wrx) = crossbeam_channel::bounded(1);
    let thread = std::thread::Builder::new()
        .name(format!("windoz-ax-{pid}"))
        .spawn(move || {
            let r = catch_unwind(AssertUnwindSafe(|| {
                run(shared, ns_app, pid, bundle_id, policy, rx, wtx)
            }));
            if r.is_err() {
                tracing::error!(pid, "AX thread panicked");
            }
        });
    let thread = match thread {
        Ok(t) => t,
        Err(e) => {
            tracing::error!(pid, "failed to spawn AX thread: {e}");
            return None;
        }
    };
    let waker = match wrx.recv_timeout(Duration::from_secs(2)) {
        Ok(w) => w,
        Err(_) => {
            tracing::error!(pid, "AX thread failed to start its run loop");
            return None;
        }
    };
    let handle = AppHandle {
        tx,
        waker,
        thread: Some(thread),
    };
    if let Some(cmd) = initial {
        handle.send(cmd);
    }
    Some(handle)
}

struct TrackedWindow {
    el: AxElement,
    kind: WindowKind,
    frame: Option<Rect>,
    title: String,
    minimized: bool,
    fullscreen: bool,
}

struct AppState {
    pid: Pid,
    bundle_id: Option<String>,
    policy: ActivationPolicy,
    ns_app: Retained<NSRunningApplication>,
    app: AxElement,
    shared: Arc<Shared>,
    rx: Receiver<AppCmd>,
    observer: Option<CFRetained<AXObserver>>,
    observer_source: Option<CFRetained<CFRunLoopSource>>,
    observer_attempts: u32,
    next_observer_attempt: Instant,
    windows: HashMap<WindowId, TrackedWindow>,
    dirty_moved: HashSet<WindowId>,
    dirty_resized: HashSet<WindowId>,
    flush_deadline: Option<Instant>,
    /// Windows whose AX element failed but that the WindowServer still lists: next re-check
    /// and the delay after it. They stay tracked until the WindowServer drops them.
    suspects: HashMap<WindowId, (Instant, Duration)>,
    /// `AXWindows` listed the app element itself (logged once per app).
    lists_itself: bool,
    stop: bool,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
    static PENDING: RefCell<Vec<(String, AxElement, WindowId)>> = const { RefCell::new(Vec::new()) };
}

fn with_state<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|cell| match cell.try_borrow_mut() {
        Ok(mut g) => g.as_mut().map(f),
        Err(_) => {
            tracing::warn!("re-entrant AX thread callback; deferring");
            None
        }
    })
}

fn default_mode() -> Option<&'static objc2_core_foundation::CFRunLoopMode> {
    // SAFETY: reading an immutable CF constant.
    unsafe { kCFRunLoopDefaultMode }
}

unsafe extern "C-unwind" fn perform_commands(_info: *mut c_void) {
    let r = catch_unwind(AssertUnwindSafe(|| {
        with_state(|st| {
            st.drain_commands();
            st.process_pending();
        });
    }));
    if r.is_err() {
        tracing::error!("panic while executing AX commands");
    }
}

unsafe extern "C-unwind" fn ax_callback(
    _observer: NonNull<AXObserver>,
    element: NonNull<AXUIElement>,
    notification: NonNull<CFString>,
    refcon: *mut c_void,
) {
    let r = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: AX passes live objects for the duration of the callback.
        let name = unsafe { notification.as_ref() }.to_string();
        let el = unsafe { AxElement::from_borrowed(element) };
        PENDING.with(|p| p.borrow_mut().push((name, el, refcon as usize as WindowId)));
        with_state(|st| st.process_pending());
    }));
    if r.is_err() {
        tracing::error!("panic in AX observer callback");
    }
}

fn run(
    shared: Arc<Shared>,
    ns_app: Retained<NSRunningApplication>,
    pid: Pid,
    bundle_id: Option<String>,
    policy: ActivationPolicy,
    rx: Receiver<AppCmd>,
    waker_tx: Sender<Waker>,
) {
    let Some(rl) = CFRunLoop::current() else {
        tracing::error!(pid, "no current CFRunLoop");
        return;
    };
    let mut ctx = CFRunLoopSourceContext {
        version: 0,
        info: std::ptr::null_mut(),
        retain: None,
        release: None,
        copyDescription: None,
        equal: None,
        hash: None,
        schedule: None,
        cancel: None,
        perform: Some(perform_commands),
    };
    // SAFETY: ctx is valid for the call; CF copies it.
    let Some(source) = (unsafe { CFRunLoopSource::new(None, 0, &mut ctx) }) else {
        tracing::error!(pid, "CFRunLoopSourceCreate failed");
        return;
    };
    rl.add_source(Some(&source), default_mode());
    if waker_tx
        .send(Waker::new(rl.clone(), source.clone()))
        .is_err()
    {
        return;
    }

    let app = AxElement::application(pid);
    app.set_messaging_timeout(AX_TIMEOUT_SECS);
    let state = AppState {
        pid,
        bundle_id,
        policy,
        ns_app,
        app,
        shared,
        rx,
        observer: None,
        observer_source: None,
        observer_attempts: 0,
        next_observer_attempt: Instant::now(),
        windows: HashMap::new(),
        dirty_moved: HashSet::new(),
        dirty_resized: HashSet::new(),
        flush_deadline: None,
        suspects: HashMap::new(),
        lists_itself: false,
        stop: false,
    };
    STATE.with(|c| *c.borrow_mut() = Some(state));
    with_state(|st| st.try_observe(false));

    loop {
        let timeout = with_state(|st| st.next_timeout()).unwrap_or(1.0);
        CFRunLoop::run_in_mode(default_mode(), timeout, false);
        let stop = with_state(|st| {
            st.tick();
            st.stop
        })
        .unwrap_or(false);
        if stop {
            break;
        }
    }

    rl.remove_source(Some(&source), default_mode());
    source.invalidate();
    let state = STATE.with(|c| c.borrow_mut().take());
    if let Some(st) = state {
        st.cleanup(&rl);
    }
    tracing::debug!(pid, "AX thread exited");
}

impl AppState {
    fn next_timeout(&self) -> f64 {
        let now = Instant::now();
        let mut t = Duration::from_secs(3600);
        if let Some(d) = self.flush_deadline {
            t = t.min(d.saturating_duration_since(now));
        }
        if self.observer.is_none() && self.observer_attempts < OBSERVER_MAX_ATTEMPTS {
            t = t.min(self.next_observer_attempt.saturating_duration_since(now));
        }
        if let Some((at, _)) = self.suspects.values().min_by_key(|(at, _)| *at) {
            t = t.min(at.saturating_duration_since(now));
        }
        t.as_secs_f64().max(0.001)
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.flush_deadline.is_some_and(|d| d <= now) {
            self.flush_frames();
        }
        self.recheck_suspects(now);
        if self.observer.is_none()
            && self.observer_attempts < OBSERVER_MAX_ATTEMPTS
            && self.next_observer_attempt <= now
            && self.try_observe(true)
        {
            self.scan(None);
        }
    }

    fn cleanup(self, rl: &CFRunLoop) {
        if let Some(src) = &self.observer_source {
            rl.remove_source(Some(src), default_mode());
        }
        let mut owners = self
            .shared
            .window_owner
            .write()
            .unwrap_or_else(|e| e.into_inner());
        for id in self.windows.keys() {
            if owners.get(id) == Some(&self.pid) {
                owners.remove(id);
            }
        }
    }

    /// Create the AXObserver and subscribe to app notifications. Apps that just launched often
    /// aren't ready (kAXErrorCannotComplete); retry with backoff.
    fn try_observe(&mut self, _is_retry: bool) -> bool {
        self.observer_attempts += 1;
        let backoff = if self.observer_attempts < 20 {
            OBSERVER_RETRY_FAST
        } else {
            OBSERVER_RETRY_SLOW
        };
        self.next_observer_attempt = Instant::now() + backoff;

        let mut raw: *mut AXObserver = std::ptr::null_mut();
        // SAFETY: out pointer valid; callback has the right signature.
        let e = unsafe { AXObserver::create(self.pid, Some(ax_callback), NonNull::from(&mut raw)) };
        let Some(raw) = NonNull::new(raw).filter(|_| e == AXError::Success) else {
            tracing::debug!(pid = self.pid, err = e.0, "AXObserverCreate failed");
            return false;
        };
        // SAFETY: Create rule, +1.
        let observer: CFRetained<AXObserver> = unsafe { CFRetained::from_raw(raw) };
        let ok = subscribe(&observer, &self.app, APP_NOTIFICATIONS, 0);
        if ok == 0 {
            tracing::debug!(
                pid = self.pid,
                attempt = self.observer_attempts,
                "app not ready for AX notifications"
            );
            return false;
        }
        // SAFETY: observer is valid.
        let src = unsafe { observer.run_loop_source() };
        if let Some(rl) = CFRunLoop::current() {
            rl.add_source(Some(&src), default_mode());
        }
        for (id, w) in &self.windows {
            subscribe(&observer, &w.el, WINDOW_NOTIFICATIONS, *id);
        }
        self.observer = Some(observer);
        self.observer_source = Some(src);
        tracing::debug!(pid = self.pid, "AX observer installed");
        true
    }

    fn drain_commands(&mut self) {
        while let Ok(cmd) = self.rx.try_recv() {
            self.handle(cmd);
            if self.stop {
                break;
            }
        }
    }

    fn handle(&mut self, cmd: AppCmd) {
        match cmd {
            AppCmd::Scan { reply } => self.scan(reply),
            AppCmd::SetFrames(frames) => self.set_frames(&frames),
            AppCmd::Focus(id) => self.focus(id),
            AppCmd::Raise(id) => {
                if let Some(w) = self.windows.get(&id) {
                    log_err("raise", id, w.el.perform(names::RAISE));
                }
            }
            AppCmd::Close(id) => self.close(id),
            AppCmd::Minimize(id) => {
                if let Some(w) = self.windows.get(&id) {
                    log_err("minimize", id, w.el.set_bool(names::MINIMIZED, true));
                }
            }
            AppCmd::SetFullscreen(id, value) => {
                if let Some(w) = self.windows.get(&id) {
                    log_err("fullscreen", id, w.el.set_bool(names::FULLSCREEN, value));
                }
            }
            AppCmd::QueryFocus => {
                self.scan(None);
                let focused = self.focused_window_id();
                self.shared.focus_changed(focused, Some(self.pid));
            }
            AppCmd::Debug(id, reply) => {
                let _ = reply.send(self.debug(id));
            }
            AppCmd::Stop => {
                self.stop = true;
                if let Some(rl) = CFRunLoop::current() {
                    rl.stop();
                }
            }
        }
    }

    fn focused_window_id(&self) -> Option<WindowId> {
        self.app
            .element(names::FOCUSED_WINDOW)
            .ok()
            .flatten()
            .and_then(|w| w.window_id().ok())
    }

    fn is_frontmost(&self) -> bool {
        self.shared.frontmost_pid.load(Ordering::Relaxed) == self.pid
    }

    fn read_attrs(
        &self,
        el: &AxElement,
        id: WindowId,
        app_focused: Option<WindowId>,
    ) -> AxWindowAttrs {
        let button = |name: &str| -> Option<ButtonAttrs> {
            el.element(name).ok().flatten().map(|b| ButtonAttrs {
                enabled: b.bool(names::ENABLED).ok().flatten(),
            })
        };
        AxWindowAttrs {
            subrole: el.string(names::SUBROLE).ok().flatten(),
            title: el.string(names::TITLE).ok().flatten(),
            identifier: el.string(names::IDENTIFIER).ok().flatten(),
            focused: el.bool(names::FOCUSED).ok().flatten(),
            main: el.bool(names::MAIN).ok().flatten(),
            close_button: button(names::CLOSE_BUTTON),
            fullscreen_button: button(names::FULLSCREEN_BUTTON),
            zoom_button: button(names::ZOOM_BUTTON),
            minimize_button: button(names::MINIMIZE_BUTTON),
            window_id: Some(id),
            app_focused_window_id: app_focused,
        }
    }

    fn classify_input<'a>(&'a self, attrs: &'a AxWindowAttrs, id: WindowId) -> ClassifyInput<'a> {
        ClassifyInput {
            attrs,
            bundle_id: self.bundle_id.as_deref(),
            activation_policy: self.policy,
            window_level: cgwindows::window_layer(id).map(WindowLevel::from_layer),
        }
    }

    /// Track a window. Returns false when it couldn't be registered.
    fn register(
        &mut self,
        el: AxElement,
        id: WindowId,
        emit: bool,
        app_focused: Option<WindowId>,
    ) -> bool {
        if self.windows.contains_key(&id) {
            return true;
        }
        // Delay new window detection while the mouse is down: apps that let you drag tabs out
        // create the window mid-drag. Ported from AeroSpace (MIT), MacApp.swift
        // (getOrRegisterAxWindow, issue #1001).
        if emit && left_mouse_down() {
            self.shared.deferred_windows.store(true, Ordering::Relaxed);
            return false;
        }
        el.set_messaging_timeout(AX_TIMEOUT_SECS);
        if let Some(obs) = &self.observer {
            if subscribe(obs, &el, WINDOW_NOTIFICATIONS, id) == 0
                && matches!(el.window_id(), Err(AxErr::InvalidElement))
            {
                return false;
            }
        }
        let attrs = self.read_attrs(&el, id, app_focused);
        let class = classify(&self.classify_input(&attrs, id));
        let w = TrackedWindow {
            frame: el.frame().ok().flatten(),
            title: attrs.title.clone().unwrap_or_default(),
            minimized: el.bool(names::MINIMIZED).ok().flatten().unwrap_or(false),
            fullscreen: el.bool(names::FULLSCREEN).ok().flatten().unwrap_or(false),
            kind: class.kind,
            el,
        };
        tracing::debug!(pid = self.pid, id, kind = ?w.kind, reason = %class.reason, title = %w.title, "window registered");
        self.windows.insert(id, w);
        self.shared.set_owner(id, self.pid);
        if emit {
            let on_screen = cgwindows::is_on_screen(id);
            if let Some(info) = self.info(id, on_screen) {
                self.shared.send(PlatformEvent::WindowCreated(info));
            }
            self.shared.poke_on_screen();
        }
        true
    }

    fn info(&self, id: WindowId, on_screen: bool) -> Option<WindowInfo> {
        let w = self.windows.get(&id)?;
        Some(WindowInfo {
            id,
            pid: self.pid,
            title: w.title.clone(),
            kind: w.kind,
            frame: w.frame.unwrap_or_default(),
            is_minimized: w.minimized,
            is_native_fullscreen: w.fullscreen,
            is_on_screen: on_screen,
        })
    }

    fn remove_window(&mut self, id: WindowId) {
        self.suspects.remove(&id);
        let Some(w) = self.windows.remove(&id) else {
            return;
        };
        if let Some(obs) = &self.observer {
            for n in WINDOW_NOTIFICATIONS {
                // SAFETY: valid observer/element; failure (element gone) is fine.
                let _ = unsafe { obs.remove_notification(w.el.as_ref(), &cfstr(n)) };
            }
        }
        self.dirty_moved.remove(&id);
        self.dirty_resized.remove(&id);
        if self.shared.owner_of(id) == Some(self.pid) {
            self.shared.remove_owner(id);
        }
        tracing::debug!(pid = self.pid, id, "window destroyed");
        self.shared.send(PlatformEvent::WindowDestroyed { id });
        self.shared.poke_on_screen();
    }

    /// A tracked window's AX element stopped working. Only forget the window when the
    /// WindowServer no longer has it: busy apps time out, and apps replace a window's element
    /// (display changes, wake) while the window itself lives on. Forgetting a live window makes
    /// it look new when it's rediscovered, which used to put it on the focused workspace.
    fn lost_element(&mut self, id: WindowId, reason: &str) {
        if !self.windows.contains_key(&id) {
            return;
        }
        if !cgwindows::exists(id) {
            self.suspects.remove(&id);
            tracing::info!(pid = self.pid, id, reason, "window gone");
            self.remove_window(id);
            return;
        }
        if self.renew_element(id) {
            self.suspects.remove(&id);
            tracing::info!(pid = self.pid, id, reason, "window kept: AX element renewed");
            return;
        }
        if !self.suspects.contains_key(&id) {
            tracing::info!(
                pid = self.pid,
                id,
                reason,
                "window kept: AX element unusable but the window still exists"
            );
            self.suspects
                .insert(id, (Instant::now() + SUSPECT_RECHECK, SUSPECT_RECHECK));
        }
    }

    /// Swap in a working AX element for `id` from the app's `AXWindows`. False when the current
    /// element works again or none was found.
    fn renew_element(&mut self, id: WindowId) -> bool {
        let Ok(els) = self.app.elements(names::WINDOWS) else {
            return false;
        };
        let Some(el) = els.into_iter().find(|e| e.window_id() == Ok(id)) else {
            return false;
        };
        el.set_messaging_timeout(AX_TIMEOUT_SECS);
        if let Some(obs) = &self.observer {
            if let Some(old) = self.windows.get(&id) {
                for n in WINDOW_NOTIFICATIONS {
                    // SAFETY: valid observer/element; failure (element gone) is fine.
                    let _ = unsafe { obs.remove_notification(old.el.as_ref(), &cfstr(n)) };
                }
            }
            subscribe(obs, &el, WINDOW_NOTIFICATIONS, id);
        }
        if let Some(w) = self.windows.get_mut(&id) {
            w.el = el;
        }
        true
    }

    fn recheck_suspects(&mut self, now: Instant) {
        let due: Vec<WindowId> = self
            .suspects
            .iter()
            .filter(|(_, (at, _))| *at <= now)
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            let works = self
                .windows
                .get(&id)
                .is_some_and(|w| w.el.window_id() == Ok(id));
            if works || !self.windows.contains_key(&id) {
                self.suspects.remove(&id);
                continue;
            }
            if !cgwindows::exists(id) {
                self.suspects.remove(&id);
                tracing::info!(pid = self.pid, id, "window gone");
                self.remove_window(id);
                continue;
            }
            if self.renew_element(id) {
                self.suspects.remove(&id);
                tracing::info!(pid = self.pid, id, "window kept: AX element renewed");
                continue;
            }
            if let Some((at, delay)) = self.suspects.get_mut(&id) {
                *delay = (*delay * 2).min(SUSPECT_RECHECK_MAX);
                *at = now + *delay;
            }
        }
    }

    /// Positive evidence that a tracked window still exists. Unknown (timeout) counts as alive.
    fn is_alive(&self, id: WindowId) -> bool {
        match self.windows.get(&id) {
            Some(w) => match w.el.window_id() {
                Ok(wid) => wid == id,
                Err(AxErr::InvalidElement) => false,
                Err(_) => !matches!(w.el.string(names::ROLE), Err(AxErr::InvalidElement)),
            },
            None => false,
        }
    }

    fn scan(&mut self, reply: Option<Sender<AppScan>>) {
        let emit = reply.is_none();
        let focused = self.focused_window_id();
        let mut listed_any = false;
        let mut lists_itself = false;
        match self.app.elements(names::WINDOWS) {
            Ok(els) => {
                listed_any = !els.is_empty();
                let mut seen = HashSet::new();
                for el in els {
                    if el.is_same(&self.app) {
                        lists_itself = true;
                        continue;
                    }
                    let Ok(id) = el.window_id() else { continue };
                    seen.insert(id);
                    self.register(el, id, emit, focused);
                }
                let gone: Vec<WindowId> = self
                    .windows
                    .keys()
                    .copied()
                    .filter(|id| !seen.contains(id))
                    .collect();
                for id in gone {
                    if !self.is_alive(id) {
                        self.lost_element(id, "missing from AXWindows");
                    }
                }
            }
            Err(e) => tracing::debug!(pid = self.pid, ?e, "reading AXWindows failed"),
        }
        if lists_itself != self.lists_itself {
            self.lists_itself = lists_itself;
            if lists_itself {
                tracing::warn!(
                    pid = self.pid,
                    "AXWindows lists the app itself instead of its windows: macOS Accessibility is returning bad data"
                );
            } else {
                tracing::info!(pid = self.pid, "AXWindows lists real windows again");
            }
        }
        let Some(reply) = reply else { return };
        let on_screen = cgwindows::on_screen_layer0();
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in &ids {
            self.refresh_window(*id);
        }
        let windows = ids
            .iter()
            .filter_map(|id| self.info(*id, on_screen.contains(id)))
            .collect();
        if let Err(late) = reply.send(AppScan {
            pid: self.pid,
            windows,
            focused,
            listed_any,
            lists_itself,
        }) {
            // The snapshot gave up waiting for us: report the windows incrementally instead.
            for w in late.0.windows {
                self.shared.send(PlatformEvent::WindowCreated(w));
            }
        }
    }

    /// Re-read frame/title/minimized/fullscreen of one window into the cache.
    fn refresh_window(&mut self, id: WindowId) {
        let Some(w) = self.windows.get_mut(&id) else {
            return;
        };
        match w.el.frame() {
            Ok(Some(f)) => w.frame = Some(f),
            Ok(None) => {}
            Err(AxErr::InvalidElement) => {
                self.lost_element(id, "invalid element on refresh");
                return;
            }
            Err(_) => {}
        }
        if let Ok(Some(t)) = w.el.string(names::TITLE) {
            w.title = t;
        }
        if let Ok(Some(m)) = w.el.bool(names::MINIMIZED) {
            w.minimized = m;
        }
        if let Ok(Some(f)) = w.el.bool(names::FULLSCREEN) {
            w.fullscreen = f;
        }
    }

    fn process_pending(&mut self) {
        loop {
            let batch: Vec<_> = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
            if batch.is_empty() {
                break;
            }
            for (name, el, refcon) in batch {
                self.on_notification(&name, el, refcon);
            }
        }
    }

    fn on_notification(&mut self, name: &str, el: AxElement, refcon: WindowId) {
        if refcon == 0 {
            match name {
                names::WINDOW_CREATED => match el.window_id() {
                    Ok(id) => {
                        let focused = self.focused_window_id();
                        self.register(el, id, true, focused);
                    }
                    Err(_) => self.scan(None),
                },
                names::FOCUSED_WINDOW_CHANGED | names::MAIN_WINDOW_CHANGED => {
                    let focused = self.focused_window_id();
                    if let Some(id) = focused {
                        if !self.windows.contains_key(&id) {
                            self.scan(None);
                        }
                    }
                    if self.is_frontmost() {
                        self.shared.focus_changed(focused, Some(self.pid));
                    }
                    self.shared.poke_on_screen();
                }
                names::APPLICATION_HIDDEN | names::APPLICATION_SHOWN => {
                    self.shared.poke_on_screen();
                }
                _ => {}
            }
            return;
        }
        let id = refcon;
        if !self.windows.contains_key(&id) {
            return;
        }
        match name {
            names::UI_ELEMENT_DESTROYED => {
                // Some apps send spurious destroyed notifications; only trust them when the
                // element is really gone.
                let alive = self
                    .windows
                    .get(&id)
                    .is_some_and(|w| w.el.window_id() == Ok(id));
                if !alive {
                    self.lost_element(id, "destroyed notification");
                }
            }
            names::MOVED | names::RESIZED => {
                if name == names::MOVED {
                    self.dirty_moved.insert(id);
                } else {
                    self.dirty_resized.insert(id);
                }
                if self.flush_deadline.is_none() {
                    self.flush_deadline = Some(Instant::now() + FRAME_COALESCE);
                    // Make the run loop return so the driver picks up the new deadline.
                    if let Some(rl) = CFRunLoop::current() {
                        rl.stop();
                    }
                }
            }
            names::MINIATURIZED | names::DEMINIATURIZED => {
                let minimized = name == names::MINIATURIZED;
                if let Some(w) = self.windows.get_mut(&id) {
                    if w.minimized != minimized {
                        w.minimized = minimized;
                        self.shared.send(if minimized {
                            PlatformEvent::WindowMinimized { id }
                        } else {
                            PlatformEvent::WindowDeminimized { id }
                        });
                    }
                }
                self.shared.poke_on_screen();
            }
            names::TITLE_CHANGED => {
                // Title changes of child elements bubble up; only the window's own title counts.
                let Some(w) = self.windows.get_mut(&id) else {
                    return;
                };
                if el.0 != w.el.0 {
                    return;
                }
                if let Ok(Some(t)) = w.el.string(names::TITLE) {
                    if t != w.title {
                        w.title = t.clone();
                        self.shared
                            .send(PlatformEvent::WindowTitleChanged { id, title: t });
                    }
                }
                // Native tab switches change the title; on-screen state may have changed.
                self.shared.poke_on_screen();
            }
            _ => {}
        }
    }

    fn flush_frames(&mut self) {
        self.flush_deadline = None;
        let moved = std::mem::take(&mut self.dirty_moved);
        let resized = std::mem::take(&mut self.dirty_resized);
        let mouse_down = left_mouse_down();
        let mut gone = Vec::new();
        for id in moved.union(&resized) {
            let Some(w) = self.windows.get_mut(id) else {
                continue;
            };
            match w.el.frame() {
                Ok(Some(f)) => {
                    if w.frame != Some(f) {
                        w.frame = Some(f);
                        self.shared.send(PlatformEvent::WindowFrameChanged {
                            id: *id,
                            frame: f,
                            mouse_down,
                        });
                    }
                }
                Err(AxErr::InvalidElement) => {
                    gone.push(*id);
                    continue;
                }
                _ => {}
            }
            if resized.contains(id) {
                if let Ok(Some(fs)) = w.el.bool(names::FULLSCREEN) {
                    if fs != w.fullscreen {
                        w.fullscreen = fs;
                        self.shared
                            .send(PlatformEvent::WindowNativeFullscreenChanged {
                                id: *id,
                                fullscreen: fs,
                            });
                        self.shared.poke_on_screen();
                    }
                }
            }
        }
        for id in gone {
            self.lost_element(id, "invalid element on move");
        }
    }

    fn set_frames(&mut self, frames: &[(WindowId, Rect)]) {
        // Disable AXEnhancedUserInterface while writing: with it on, some apps animate every
        // frame change. Ported from AeroSpace (MIT), MacApp.swift (`disableAnimations`), which
        // took it from yabai / Rectangle.
        let eui = self.app.bool(names::ENHANCED_USER_INTERFACE).ok().flatten() == Some(true);
        if eui {
            let _ = self.app.set_bool(names::ENHANCED_USER_INTERFACE, false);
        }
        for (id, target) in frames {
            let Some(w) = self.windows.get(id) else {
                tracing::debug!(id, "SetFrame for untracked window");
                continue;
            };
            match set_frame(&w.el, *target) {
                Ok(()) => {}
                Err(AxErr::InvalidElement) => {
                    self.lost_element(*id, "invalid element on set frame");
                    if let Some(w) = self.windows.get(id).filter(|_| !self.suspects.contains_key(id)) {
                        // Renewed element: write the frame now.
                        log_err("set frame", *id, set_frame(&w.el, *target));
                    }
                }
                Err(e) => tracing::debug!(id, ?e, "SetFrame failed"),
            }
        }
        if eui {
            let _ = self.app.set_bool(names::ENHANCED_USER_INTERFACE, true);
        }
    }

    /// Ported from AeroSpace (MIT), MacApp.swift (`nativeFocus`): make the window main and
    /// raise it first, so it's already on top by the time the app activates.
    #[allow(deprecated)]
    fn focus(&mut self, id: WindowId) {
        match self.windows.get(&id) {
            Some(w) => {
                log_err("set AXMain", id, w.el.set_bool(names::MAIN, true));
                log_err("raise", id, w.el.perform(names::RAISE));
            }
            None => tracing::debug!(id, "focus: untracked window"),
        }
        self.ns_app
            .activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps);
    }

    /// Ported from AeroSpace (MIT), MacApp.swift (`closeAndUnregisterAxWindow`): press the close
    /// button rather than terminating anything.
    fn close(&mut self, id: WindowId) {
        let Some(w) = self.windows.get(&id) else {
            return;
        };
        match w.el.element(names::CLOSE_BUTTON) {
            Ok(Some(b)) => log_err("close", id, b.perform(names::PRESS)),
            Ok(None) => tracing::debug!(id, "close: window has no close button"),
            Err(e) => tracing::debug!(id, ?e, "close: reading close button failed"),
        }
    }

    fn debug(&self, id: WindowId) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let Some(w) = self.windows.get(&id) else {
            return format!("window {id} is not tracked by app {}", self.pid);
        };
        let focused = self.focused_window_id();
        let attrs = self.read_attrs(&w.el, id, focused);
        let input = self.classify_input(&attrs, id);
        let class = classify(&input);
        let _ = writeln!(
            out,
            "Window {id}  pid {}  app {:?}",
            self.pid, self.bundle_id
        );
        let _ = writeln!(out, "kind: {:?}  ({})", class.kind, class.reason);
        let _ = writeln!(
            out,
            "activation policy: {:?}  window level: {:?}  on screen: {}",
            input.activation_policy,
            input.window_level,
            cgwindows::is_on_screen(id)
        );
        let _ = writeln!(out, "heuristic inputs: {attrs:#?}");
        let _ = writeln!(out, "attributes:");
        match w.el.attribute_names() {
            Ok(names_list) => {
                for n in names_list {
                    if n == "AXChildren" || n == "AXChildrenInNavigationOrder" {
                        continue;
                    }
                    let v = match w.el.attr(&n) {
                        Ok(Some(v)) => describe_value(&v),
                        Ok(None) => "null".into(),
                        Err(e) => format!("<error {e:?}>"),
                    };
                    let _ = writeln!(out, "  {n} = {v}");
                }
            }
            Err(e) => {
                let _ = writeln!(out, "  <error {e:?}>");
            }
        }
        out
    }
}

/// Size, then position, then size again: some apps clamp the size to the current screen
/// before the move. Skips writes when nothing changed.
/// Ported from AeroSpace (MIT), MacApp.swift (`setFrame`, issues #143 / #335).
fn set_frame(el: &AxElement, target: Rect) -> Result<(), AxErr> {
    let current = el.frame()?;
    if let Some(cur) = current {
        if frame_unchanged(cur, target) {
            return Ok(());
        }
    }
    let size_differs = current.is_none_or(|c| {
        (c.width - target.width).abs() > 0.5 || (c.height - target.height).abs() > 0.5
    });
    let pos_differs =
        current.is_none_or(|c| (c.x - target.x).abs() > 0.5 || (c.y - target.y).abs() > 0.5);
    if size_differs {
        el.set_size(target.width, target.height)?;
    }
    if pos_differs {
        el.set_position(Point {
            x: target.x,
            y: target.y,
        })?;
    }
    el.set_size(target.width, target.height)?;
    Ok(())
}

fn subscribe(observer: &AXObserver, el: &AxElement, notifs: &[&str], refcon: WindowId) -> usize {
    let mut ok = 0;
    for n in notifs {
        // SAFETY: refcon is an integer smuggled through the pointer; never dereferenced.
        let e = unsafe {
            observer.add_notification(el.as_ref(), &cfstr(n), refcon as usize as *mut c_void)
        };
        match e {
            AXError::Success | AXError::NotificationAlreadyRegistered => ok += 1,
            AXError::InvalidUIElement => return 0,
            other => tracing::trace!(
                notification = n,
                err = other.0,
                "AXObserverAddNotification failed"
            ),
        }
    }
    ok
}

fn log_err(what: &str, id: WindowId, r: Result<(), AxErr>) {
    if let Err(e) = r {
        tracing::debug!(id, ?e, "{what} failed");
    }
}
