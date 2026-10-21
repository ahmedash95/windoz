//! Live smoke test that only touches a window it creates itself.
//!
//! The example re-launches itself as a child process (`--child-window`) that opens one small
//! NSWindow titled "windoz-move-test". The window has no fullscreen capability, so it classifies
//! as a dialog and window managers (AeroSpace) float it instead of re-tiling everything.
//! The parent then finds the window through the platform, applies SetFrame / FocusWindow /
//! CloseWindow to that window only, checks the resulting events, and kills the child.
//!
//!   cargo run -p windoz-macos --example move_own_window

use std::process::{Child, Command};
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{ns_string, NSPoint, NSRect, NSSize};
use windoz_macos::{main_thread, Platform};
use windoz_types::{Effect, PlatformEvent, Rect, WindowId, WindowInfo};

const TITLE: &str = "windoz-move-test";
const TITLE2: &str = "windoz-move-test-2";

fn child_main() {
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let mut windows = Vec::new();
    for (i, title) in [
        ns_string!("windoz-move-test"),
        ns_string!("windoz-move-test-2"),
    ]
    .into_iter()
    .enumerate()
    {
        let rect = NSRect::new(
            NSPoint::new(200.0 + 60.0 * i as f64, 200.0),
            NSSize::new(420.0, 260.0),
        );
        // SAFETY: standard NSWindow initializer.
        let window: Retained<NSWindow> = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect,
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: we keep the windows alive for the whole run.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(title);
        window.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenNone);
        window.makeKeyAndOrderFront(None);
        windows.push(window);
    }
    app.run();
    drop(windows);
}

thread_local! {
    /// Last `FocusChanged` window seen by `wait_for` (the platform de-duplicates focus events).
    static LAST_FOCUS: std::cell::Cell<Option<WindowId>> = const { std::cell::Cell::new(None) };
    /// Every window reported so far (WindowCreated / Snapshot).
    static SEEN: std::cell::RefCell<Vec<WindowInfo>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn wait_for<T>(
    rx: &Receiver<PlatformEvent>,
    timeout: Duration,
    mut f: impl FnMut(&PlatformEvent) -> Option<T>,
) -> Option<T> {
    let deadline = Instant::now() + timeout;
    while let Ok(ev) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        match &ev {
            PlatformEvent::FocusChanged { window, .. } => LAST_FOCUS.set(*window),
            PlatformEvent::Snapshot {
                focused_window,
                windows,
                ..
            } => {
                LAST_FOCUS.set(*focused_window);
                SEEN.with(|s| s.borrow_mut().extend(windows.iter().cloned()));
            }
            PlatformEvent::WindowCreated(w) => SEEN.with(|s| s.borrow_mut().push(w.clone())),
            _ => {}
        }
        if let Some(t) = f(&ev) {
            return Some(t);
        }
    }
    None
}

fn find_window(
    rx: &Receiver<PlatformEvent>,
    platform: &Platform,
    child_pid: i32,
    title: &str,
) -> Option<WindowInfo> {
    let pick = |ws: &[WindowInfo]| {
        ws.iter()
            .find(|w| w.pid == child_pid && w.title == title)
            .cloned()
    };
    if let Some(w) = SEEN.with(|s| pick(&s.borrow())) {
        return Some(w);
    }
    let found = wait_for(rx, Duration::from_secs(6), |ev| match ev {
        PlatformEvent::WindowCreated(w) if w.pid == child_pid && w.title == title => {
            Some(w.clone())
        }
        PlatformEvent::Snapshot { windows, .. } => pick(windows),
        _ => None,
    });
    if found.is_some() {
        return found;
    }
    println!("child window not reported incrementally; requesting Resync");
    platform.apply(vec![Effect::Resync]);
    wait_for(rx, Duration::from_secs(6), |ev| match ev {
        PlatformEvent::Snapshot { windows, .. } => pick(windows),
        PlatformEvent::WindowCreated(w) if w.pid == child_pid && w.title == title => {
            Some(w.clone())
        }
        _ => None,
    })
}

fn run_test(
    platform: &Platform,
    rx: &Receiver<PlatformEvent>,
    child: &mut Child,
) -> Result<(), String> {
    let child_pid = child.id() as i32;
    // Initial snapshot first.
    let monitors = wait_for(rx, Duration::from_secs(5), |ev| match ev {
        PlatformEvent::Snapshot { monitors, .. } => Some(monitors.clone()),
        _ => None,
    })
    .ok_or("no initial snapshot")?;
    let vis = monitors
        .iter()
        .find(|m| m.is_main)
        .map(|m| m.visible_frame)
        .ok_or("no main monitor")?;

    let w = find_window(rx, platform, child_pid, TITLE).ok_or("child window was never reported")?;
    println!(
        "found own window: id={} kind={:?} frame={:?} on_screen={}",
        w.id, w.kind, w.frame, w.is_on_screen
    );
    let id: WindowId = w.id;

    // SetFrame on our window only.
    let target = Rect::new(vis.x + 120.0, vis.y + 90.0, 520.0, 330.0);
    let started = Instant::now();
    platform.apply(vec![Effect::SetFrame { id, frame: target }]);
    let changed = wait_for(rx, Duration::from_secs(3), |ev| match ev {
        PlatformEvent::WindowFrameChanged {
            id: wid,
            frame,
            mouse_down,
        } if *wid == id => Some((*frame, *mouse_down)),
        _ => None,
    });
    match changed {
        Some((frame, mouse_down)) => println!(
            "WindowFrameChanged after {:?}: {frame:?} mouse_down={mouse_down} (target {target:?}, match={})",
            started.elapsed(),
            frame.approx_eq(&target, 1.0)
        ),
        None => return Err("no WindowFrameChanged after SetFrame".into()),
    }

    // Read back through the debug dump (AX position/size, classification).
    let dump = platform.debug_window(id);
    for line in dump.lines().filter(|l| {
        l.starts_with("Window ")
            || l.starts_with("kind:")
            || l.contains("AXPosition =")
            || l.contains("AXSize =")
            || l.contains("AXSubrole =")
            || l.contains("AXFullScreenButton =")
    }) {
        println!("  debug: {}", line.trim());
    }

    // A second identical SetFrame must be skipped (no frame event).
    platform.apply(vec![Effect::SetFrame { id, frame: target }]);
    let again = wait_for(rx, Duration::from_millis(800), |ev| match ev {
        PlatformEvent::WindowFrameChanged { id: wid, frame, .. } if *wid == id => Some(*frame),
        _ => None,
    });
    println!(
        "repeat SetFrame produced frame event: {again:?} (expected None unless the WM moved it)"
    );

    // Focus: bounce between our two windows so a real focus change must happen.
    let second = find_window(rx, platform, child_pid, TITLE2)
        .ok_or("second child window was never reported")?;
    let mut focus_ok = true;
    for target_id in [second.id, id] {
        if LAST_FOCUS.get() == Some(target_id) {
            println!("window {target_id} already focused; skipping");
            continue;
        }
        let started = Instant::now();
        platform.apply(vec![Effect::FocusWindow { id: target_id }]);
        let got = wait_for(rx, Duration::from_secs(3), |ev| match ev {
            PlatformEvent::FocusChanged {
                window: Some(wid),
                pid,
            } if *wid == target_id => Some(*pid),
            _ => None,
        });
        println!(
            "FocusWindow {target_id} -> FocusChanged: {}",
            got.map(|p| format!("yes after {:?} (pid {p:?})", started.elapsed()))
                .unwrap_or_else(|| "NO".into())
        );
        focus_ok &= got.is_some();
    }
    let focused = focus_ok.then_some(());

    // Close it (presses the close button) and expect WindowDestroyed.
    platform.apply(vec![Effect::CloseWindow { id }]);
    let destroyed = wait_for(rx, Duration::from_secs(3), |ev| match ev {
        PlatformEvent::WindowDestroyed { id: wid } if *wid == id => Some(()),
        _ => None,
    });
    println!("WindowDestroyed after CloseWindow: {}", destroyed.is_some());
    if focused.is_none() || destroyed.is_none() {
        return Err("focus or close did not produce the expected event".into());
    }
    Ok(())
}

fn main() {
    if std::env::args().any(|a| a == "--child-window") {
        child_main();
        return;
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "windoz_macos=info".into()),
        )
        .init();
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    windoz_macos::set_accessory_activation_policy();
    if !windoz_macos::is_trusted(false) {
        eprintln!("Accessibility is not granted for this process");
        std::process::exit(1);
    }

    let (tx, rx) = crossbeam_channel::unbounded();
    let platform = Platform::start(tx);

    let exe = std::env::current_exe().expect("current exe");
    let mut child = Command::new(exe)
        .arg("--child-window")
        .spawn()
        .expect("spawn child");
    println!("spawned child window process pid {}", child.id());

    let p = platform.clone();
    std::thread::spawn(move || {
        let result = run_test(&p, &rx, &mut child);
        let _ = child.kill();
        let _ = child.wait();
        p.stop();
        let code = match result {
            Ok(()) => {
                println!("PASS");
                0
            }
            Err(e) => {
                println!("FAIL: {e}");
                1
            }
        };
        main_thread::run_on_main(move || std::process::exit(code));
    });
    app.run();
}
