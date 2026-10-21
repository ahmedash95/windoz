//! Read-only smoke test: start the platform, print the initial Snapshot, then print events for
//! ~10 seconds. Applies no effects.
//!
//!   cargo run -p windoz-macos --example snapshot
//!   WINDOZ_HIDE_TITLES=1 cargo run -p windoz-macos --example snapshot   # redact window titles
//!   SNAPSHOT_SECS=30 ...                                                  # listen longer

use std::time::{Duration, Instant};

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use windoz_macos::{main_thread, Platform};
use windoz_types::{PlatformEvent, WindowInfo};

fn title(t: &str) -> String {
    if std::env::var_os("WINDOZ_HIDE_TITLES").is_some() {
        format!("<{} chars>", t.chars().count())
    } else {
        let short: String = t.chars().take(50).collect();
        format!("{short:?}")
    }
}

fn print_window(w: &WindowInfo, app: &str) {
    println!(
        "  win {:>6} pid {:>6} {:<18} {:<8} on_screen={:<5} min={:<5} fs={:<5} ({:.0},{:.0} {:.0}x{:.0}) {}",
        w.id,
        w.pid,
        app,
        format!("{:?}", w.kind),
        w.is_on_screen,
        w.is_minimized,
        w.is_native_fullscreen,
        w.frame.x,
        w.frame.y,
        w.frame.width,
        w.frame.height,
        title(&w.title)
    );
}

fn main() {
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

    let secs: u64 = std::env::var("SNAPSHOT_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);
    let (tx, rx) = crossbeam_channel::unbounded();
    let started = Instant::now();
    let platform = Platform::start(tx);
    println!("Platform::start returned after {:?}", started.elapsed());

    let p = platform.clone();
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(secs);
        let mut names = std::collections::HashMap::new();
        while let Ok(ev) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            match ev {
                PlatformEvent::Snapshot {
                    monitors,
                    apps,
                    windows,
                    focused_window,
                    focused_app,
                } => {
                    println!("== Snapshot after {:?}", started.elapsed());
                    println!("monitors ({}):", monitors.len());
                    for m in &monitors {
                        println!(
                            "  display {} {:?} appkit#{} main={} frame=({:.0},{:.0} {:.0}x{:.0}) visible=({:.0},{:.0} {:.0}x{:.0})",
                            m.display_id, m.name, m.appkit_screen_index, m.is_main,
                            m.frame.x, m.frame.y, m.frame.width, m.frame.height,
                            m.visible_frame.x, m.visible_frame.y, m.visible_frame.width, m.visible_frame.height
                        );
                    }
                    println!("apps ({}):", apps.len());
                    for a in &apps {
                        names.insert(a.pid, a.name.clone());
                        println!(
                            "  pid {:>6} {:<24} {:?} hidden={}",
                            a.pid, a.name, a.bundle_id, a.is_hidden
                        );
                    }
                    println!("windows ({}):", windows.len());
                    for w in &windows {
                        print_window(w, names.get(&w.pid).map(String::as_str).unwrap_or("?"));
                    }
                    println!("focused_app={focused_app:?} focused_window={focused_window:?}");
                    println!("== events for {secs}s");
                }
                PlatformEvent::WindowCreated(w) => {
                    print!("[{:>6.2}s] WindowCreated ", started.elapsed().as_secs_f64());
                    print_window(&w, names.get(&w.pid).map(String::as_str).unwrap_or("?"));
                }
                PlatformEvent::WindowTitleChanged { id, title: t } => {
                    println!(
                        "[{:>6.2}s] WindowTitleChanged {id} {}",
                        started.elapsed().as_secs_f64(),
                        title(&t)
                    );
                }
                PlatformEvent::AppLaunched(a) => {
                    names.insert(a.pid, a.name.clone());
                    println!(
                        "[{:>6.2}s] AppLaunched pid {} {}",
                        started.elapsed().as_secs_f64(),
                        a.pid,
                        a.name
                    );
                }
                other => println!("[{:>6.2}s] {other:?}", started.elapsed().as_secs_f64()),
            }
        }
        println!("done listening; stopping");
        p.stop();
        main_thread::run_on_main(|| std::process::exit(0));
    });

    app.run();
}
