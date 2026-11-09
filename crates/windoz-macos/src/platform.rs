//! Orchestration: app tracking, snapshots, resync, the on-screen debouncer.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use crossbeam_channel::RecvTimeoutError;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::NSRunningApplication;
use windoz_types::{AppInfo, MonitorInfo, Pid, PlatformEvent, WindowId};

use crate::app_thread;
use crate::cgwindows;
use crate::mainq;
use crate::monitors;
use crate::shared::{lock, AppCmd, AppScan, Shared, DEBOUNCE_ON_SCREEN};

/// How long a snapshot waits for slow apps. Late apps report their windows as
/// `WindowCreated` afterwards.
const SNAPSHOT_DEADLINE: Duration = Duration::from_secs(3);

/// Start tracking an app (no-op if already tracked). Returns true when a thread was spawned.
pub fn track_app(
    shared: &Arc<Shared>,
    ns_app: Retained<NSRunningApplication>,
    initial: Option<AppCmd>,
) -> bool {
    let pid = ns_app.processIdentifier();
    if lock(&shared.apps).contains_key(&pid) {
        return false;
    }
    let Some(handle) = app_thread::spawn(shared.clone(), ns_app, initial) else {
        return false;
    };
    let mut apps = lock(&shared.apps);
    if apps.contains_key(&pid) {
        // Lost a race with another tracker; stop the duplicate.
        handle.send(AppCmd::Stop);
        return false;
    }
    apps.insert(pid, handle);
    true
}

/// Stop an app's thread and report its windows as destroyed.
pub fn untrack_app(shared: &Arc<Shared>, pid: Pid, emit: bool) {
    if let Some(h) = lock(&shared.apps).remove(&pid) {
        h.send(AppCmd::Stop);
    }
    let gone: Vec<WindowId> = {
        let mut owners = shared
            .window_owner
            .write()
            .unwrap_or_else(|e| e.into_inner());
        let ids: Vec<WindowId> = owners
            .iter()
            .filter(|(_, p)| **p == pid)
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            owners.remove(id);
        }
        ids
    };
    if emit {
        for id in gone {
            shared.send(PlatformEvent::WindowDestroyed { id });
        }
        shared.send(PlatformEvent::AppTerminated { pid });
        shared.poke_on_screen();
    }
}

/// Ask every tracked app for its windows and assemble a `Snapshot`.
/// Also returns the names of the apps whose `AXWindows` listed the app itself, when that
/// points at macOS Accessibility being broken (see `accessibility_looks_broken`).
pub fn collect_snapshot(
    shared: &Arc<Shared>,
    monitors: Vec<MonitorInfo>,
    apps: Vec<AppInfo>,
) -> (PlatformEvent, Option<Vec<String>>) {
    let (tx, rx) = crossbeam_channel::unbounded::<AppScan>();
    let pids: Vec<Pid> = lock(&shared.apps).keys().copied().collect();
    let mut waiting = 0;
    for pid in &pids {
        if shared.send_to_app(
            *pid,
            AppCmd::Scan {
                reply: Some(tx.clone()),
            },
        ) {
            waiting += 1;
        }
    }
    drop(tx);
    let deadline = Instant::now() + SNAPSHOT_DEADLINE;
    let mut scans: HashMap<Pid, AppScan> = HashMap::new();
    while scans.len() < waiting {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(scan) => {
                scans.insert(scan.pid, scan);
            }
            Err(RecvTimeoutError::Timeout) => {
                let slow: Vec<Pid> = pids
                    .iter()
                    .copied()
                    .filter(|p| !scans.contains_key(p))
                    .collect();
                tracing::warn!(?slow, "apps did not answer the snapshot in time");
                break;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(rx);

    let listed = scans.values().filter(|s| s.listed_any).count();
    let lists_itself: Vec<Pid> = scans
        .values()
        .filter(|s| s.lists_itself)
        .map(|s| s.pid)
        .collect();
    let broken = accessibility_looks_broken(listed, lists_itself.len()).then(|| {
        let mut names: Vec<String> = apps
            .iter()
            .filter(|a| lists_itself.contains(&a.pid))
            .map(|a| a.name.clone())
            .collect();
        names.sort_unstable_by_key(|n| n.to_lowercase());
        names
    });

    let frontmost = shared.frontmost_pid.load(Ordering::Relaxed);
    let focused_app = (frontmost > 0).then_some(frontmost);
    let focused_window = focused_app
        .and_then(|p| scans.get(&p))
        .and_then(|s| s.focused);
    let mut windows: Vec<_> = scans.into_values().flat_map(|s| s.windows).collect();
    windows.sort_by_key(|w| w.id);
    let mut on: Vec<WindowId> = windows
        .iter()
        .filter(|w| w.is_on_screen)
        .map(|w| w.id)
        .collect();
    on.sort_unstable();
    *lock(&shared.last_on_screen) = Some(on);
    *lock(&shared.last_focus) = Some((focused_window, focused_app));
    let apps = apps
        .into_iter()
        .filter(|a| lock(&shared.apps).contains_key(&a.pid))
        .collect();
    let snapshot = PlatformEvent::Snapshot {
        monitors,
        apps,
        windows,
        focused_window,
        focused_app,
    };
    (snapshot, broken)
}

/// Several apps answering `AXWindows` with themselves means macOS Accessibility itself is
/// broken, not one odd app: at least two, and at least half of the apps that listed anything.
/// Seen on macOS 26 after a logout without a reboot; only a reboot fixed it.
fn accessibility_looks_broken(listed: usize, lists_itself: usize) -> bool {
    lists_itself >= 2 && lists_itself * 2 >= listed
}

/// Tell the core once when Accessibility breaks, and when it works again.
fn report_accessibility(shared: &Shared, broken: Option<Vec<String>>) {
    match broken {
        Some(apps) => {
            if !shared.accessibility_broken.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    ?apps,
                    "macOS Accessibility is broken: apps list themselves instead of their windows, so windoz sees no windows. Restarting the Mac fixes it."
                );
                shared.send(PlatformEvent::AccessibilityBroken { apps });
            }
        }
        None => {
            if shared.accessibility_broken.swap(false, Ordering::Relaxed) {
                tracing::info!("macOS Accessibility reports windows again");
                shared.send(PlatformEvent::AccessibilityRecovered);
            }
        }
    }
}

/// Main-thread portion of a (re)sync: monitors, running apps, frontmost app.
pub struct MainSnapshot {
    pub monitors: Vec<MonitorInfo>,
    pub apps: Vec<Retained<NSRunningApplication>>,
    pub frontmost: Option<Pid>,
}

pub fn main_snapshot(mtm: MainThreadMarker) -> MainSnapshot {
    MainSnapshot {
        monitors: monitors::read_monitors(mtm),
        apps: monitors::running_manageable_apps(),
        frontmost: monitors::frontmost_pid(),
    }
}

/// Reconcile tracked apps with the running ones, then send a fresh snapshot. Blocking; call
/// from a background thread.
pub fn resync_blocking(shared: &Arc<Shared>) {
    let Some(ms) = mainq::run_on_main_sync(Duration::from_secs(2), || {
        MainThreadMarker::new().map(main_snapshot)
    })
    .flatten() else {
        tracing::warn!("resync: main thread unavailable");
        return;
    };
    sync_and_snapshot(shared, ms);
}

pub fn sync_and_snapshot(shared: &Arc<Shared>, ms: MainSnapshot) {
    if let Some(p) = ms.frontmost {
        shared.frontmost_pid.store(p, Ordering::Relaxed);
    }
    let running: HashMap<Pid, AppInfo> = ms
        .apps
        .iter()
        .map(|a| (a.processIdentifier(), monitors::app_info(a)))
        .collect();
    let tracked: Vec<Pid> = lock(&shared.apps).keys().copied().collect();
    for pid in tracked {
        if !running.contains_key(&pid) {
            untrack_app(shared, pid, false);
        }
    }
    for app in ms.apps {
        // Its windows are reported through the snapshot request below.
        track_app(shared, app, None);
    }
    let (snapshot, broken) = collect_snapshot(shared, ms.monitors, running.into_values().collect());
    shared.events.send_snapshot(snapshot);
    report_accessibility(shared, broken);
}

pub fn spawn_resync(shared: &Arc<Shared>) {
    let shared = shared.clone();
    let r = std::thread::Builder::new()
        .name("windoz-resync".into())
        .spawn(move || resync_blocking(&shared));
    if let Err(e) = r {
        tracing::error!("failed to spawn resync thread: {e}");
    }
}

/// Debounced `OnScreenChanged`: waits for 300ms of quiet (at most 1s) after a poke.
pub fn spawn_on_screen_debouncer(shared: &Arc<Shared>) {
    let (tx, rx) = crossbeam_channel::bounded::<()>(1);
    *lock(&shared.onscreen_tx) = Some(tx);
    let weak: Weak<Shared> = Arc::downgrade(shared);
    let r = std::thread::Builder::new()
        .name("windoz-onscreen".into())
        .spawn(move || loop {
            if rx.recv().is_err() {
                return;
            }
            let start = Instant::now();
            loop {
                match rx.recv_timeout(DEBOUNCE_ON_SCREEN) {
                    Ok(()) if start.elapsed() < Duration::from_secs(1) => continue,
                    Ok(()) | Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            let Some(shared) = weak.upgrade() else { return };
            if shared.stopped.load(Ordering::Relaxed) {
                return;
            }
            let known = shared.known_windows();
            let mut on: Vec<WindowId> = cgwindows::on_screen_layer0()
                .into_iter()
                .filter(|id| known.contains(id))
                .collect();
            on.sort_unstable();
            let mut last = lock(&shared.last_on_screen);
            if last.as_ref() != Some(&on) {
                *last = Some(on.clone());
                drop(last);
                shared.send(PlatformEvent::OnScreenChanged { on_screen: on });
            }
        });
    if let Err(e) = r {
        tracing::error!("failed to spawn on-screen thread: {e}");
    }
}

/// Rescan every tracked app (used after a mouse-up when new windows were deferred).
pub fn rescan_all(shared: &Arc<Shared>) {
    let pids: Vec<Pid> = lock(&shared.apps).keys().copied().collect();
    for pid in pids {
        shared.send_to_app(pid, AppCmd::Scan { reply: None });
    }
}

#[cfg(test)]
mod tests {
    use super::accessibility_looks_broken;

    #[test]
    fn one_odd_app_is_not_broken_accessibility() {
        assert!(!accessibility_looks_broken(12, 1));
        assert!(!accessibility_looks_broken(1, 1));
    }

    #[test]
    fn most_apps_listing_themselves_is_broken_accessibility() {
        // 2026-11-09: 11 of the 13 apps that listed anything answered with themselves.
        assert!(accessibility_looks_broken(13, 11));
        assert!(accessibility_looks_broken(2, 2));
        assert!(accessibility_looks_broken(4, 2));
    }

    #[test]
    fn a_few_apps_among_many_healthy_ones_is_not_broken() {
        assert!(!accessibility_looks_broken(10, 2));
        assert!(!accessibility_looks_broken(0, 0));
    }
}
