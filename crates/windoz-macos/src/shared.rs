//! State shared between the main thread, the per-app AX threads, the on-screen debouncer and
//! callers of `Platform::apply`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Mutex, MutexGuard, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::Sender;
use objc2_core_foundation::{CFRetained, CFRunLoop, CFRunLoopSource};
use windoz_types::{Pid, PlatformEvent, Rect, WindowId, WindowInfo};

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Event channel with a startup gate: incremental events are buffered until the initial
/// `Snapshot` has been sent, so the core always sees the snapshot first.
pub struct EventSink {
    tx: Sender<PlatformEvent>,
    gate: Mutex<Gate>,
}

struct Gate {
    open: bool,
    buffer: Vec<PlatformEvent>,
}

impl EventSink {
    pub fn new(tx: Sender<PlatformEvent>) -> Self {
        Self {
            tx,
            gate: Mutex::new(Gate {
                open: false,
                buffer: Vec::new(),
            }),
        }
    }

    pub fn send(&self, ev: PlatformEvent) {
        let mut g = lock(&self.gate);
        if g.open {
            if self.tx.send(ev).is_err() {
                tracing::debug!("event receiver dropped");
            }
        } else {
            g.buffer.push(ev);
        }
    }

    /// Sends a snapshot. The first one opens the gate and flushes buffered events after it.
    pub fn send_snapshot(&self, snapshot: PlatformEvent) {
        let mut g = lock(&self.gate);
        let _ = self.tx.send(snapshot);
        if !g.open {
            g.open = true;
            for ev in std::mem::take(&mut g.buffer) {
                let _ = self.tx.send(ev);
            }
        }
    }
}

/// Commands executed on an app's AX thread.
pub enum AppCmd {
    /// Re-read `AXWindows`. With `reply`, answer with all tracked windows (snapshot) and don't
    /// emit `WindowCreated`; without, emit created/destroyed events for differences.
    Scan {
        reply: Option<Sender<AppScan>>,
    },
    SetFrames(Vec<(WindowId, Rect)>),
    Focus(WindowId),
    Raise(WindowId),
    Close(WindowId),
    Minimize(WindowId),
    SetFullscreen(WindowId, bool),
    /// App became frontmost: rescan and emit `FocusChanged` for its focused window.
    QueryFocus,
    Debug(WindowId, Sender<String>),
    Stop,
}

pub struct AppScan {
    pub pid: Pid,
    pub windows: Vec<WindowInfo>,
    pub focused: Option<WindowId>,
    /// `AXWindows` had at least one entry.
    pub listed_any: bool,
    /// `AXWindows` held the application element itself instead of windows. macOS does this
    /// for every app when its Accessibility service is broken (seen after a logout without a
    /// reboot), and windoz then can't see any window.
    pub lists_itself: bool,
}

/// Wakes an app thread's CFRunLoop so it drains its command channel.
pub struct Waker {
    run_loop: CFRetained<CFRunLoop>,
    source: CFRetained<CFRunLoopSource>,
}

// SAFETY: CFRunLoopSourceSignal and CFRunLoopWakeUp are documented as thread-safe; nothing else
// is called on these handles off their thread.
unsafe impl Send for Waker {}
unsafe impl Sync for Waker {}

impl Waker {
    pub fn new(run_loop: CFRetained<CFRunLoop>, source: CFRetained<CFRunLoopSource>) -> Self {
        Self { run_loop, source }
    }

    pub fn wake(&self) {
        self.source.signal();
        self.run_loop.wake_up();
    }
}

pub struct AppHandle {
    pub tx: Sender<AppCmd>,
    pub waker: Waker,
    pub thread: Option<JoinHandle<()>>,
}

impl AppHandle {
    pub fn send(&self, cmd: AppCmd) {
        if self.tx.send(cmd).is_ok() {
            self.waker.wake();
        }
    }
}

pub struct Shared {
    pub events: EventSink,
    pub apps: Mutex<HashMap<Pid, AppHandle>>,
    pub window_owner: RwLock<HashMap<WindowId, Pid>>,
    /// pid of `NSWorkspace.frontmostApplication`, updated on did-activate. 0 = unknown.
    pub frontmost_pid: AtomicI32,
    pub last_focus: Mutex<Option<(Option<WindowId>, Option<Pid>)>>,
    pub last_on_screen: Mutex<Option<Vec<WindowId>>>,
    pub onscreen_tx: Mutex<Option<Sender<()>>>,
    /// A new window was seen while the left mouse button was down (tab drag-out); rescan on
    /// mouse up.
    pub deferred_windows: AtomicBool,
    /// The last snapshot found macOS Accessibility broken (and reported it).
    pub accessibility_broken: AtomicBool,
    pub stopped: AtomicBool,
}

impl Shared {
    pub fn new(events: Sender<PlatformEvent>) -> Self {
        Self {
            events: EventSink::new(events),
            apps: Mutex::new(HashMap::new()),
            window_owner: RwLock::new(HashMap::new()),
            frontmost_pid: AtomicI32::new(0),
            last_focus: Mutex::new(None),
            last_on_screen: Mutex::new(None),
            onscreen_tx: Mutex::new(None),
            deferred_windows: AtomicBool::new(false),
            accessibility_broken: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
        }
    }

    pub fn send(&self, ev: PlatformEvent) {
        if !self.stopped.load(Ordering::Relaxed) {
            self.events.send(ev);
        }
    }

    pub fn owner_of(&self, id: WindowId) -> Option<Pid> {
        self.window_owner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .copied()
    }

    pub fn set_owner(&self, id: WindowId, pid: Pid) {
        self.window_owner
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, pid);
    }

    pub fn remove_owner(&self, id: WindowId) {
        self.window_owner
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
    }

    pub fn known_windows(&self) -> HashSet<WindowId> {
        self.window_owner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .copied()
            .collect()
    }

    pub fn send_to_app(&self, pid: Pid, cmd: AppCmd) -> bool {
        match lock(&self.apps).get(&pid) {
            Some(h) => {
                h.send(cmd);
                true
            }
            None => false,
        }
    }

    pub fn send_to_window_owner(&self, id: WindowId, make: impl FnOnce() -> AppCmd) {
        match self.owner_of(id) {
            Some(pid) => {
                if !self.send_to_app(pid, make()) {
                    tracing::debug!(id, pid, "window owner app thread is gone");
                }
            }
            None => tracing::debug!(id, "effect for unknown window"),
        }
    }

    /// Emit `FocusChanged` unless it repeats the last one.
    pub fn focus_changed(&self, window: Option<WindowId>, pid: Option<Pid>) {
        let mut last = lock(&self.last_focus);
        if *last == Some((window, pid)) {
            return;
        }
        *last = Some((window, pid));
        drop(last);
        self.send(PlatformEvent::FocusChanged { window, pid });
        self.poke_on_screen();
    }

    /// Schedule a debounced on-screen recomputation.
    pub fn poke_on_screen(&self) {
        if let Some(tx) = lock(&self.onscreen_tx).as_ref() {
            let _ = tx.try_send(());
        }
    }
}

pub const DEBOUNCE_ON_SCREEN: Duration = Duration::from_millis(300);
