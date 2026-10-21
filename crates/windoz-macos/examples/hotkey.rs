//! Registers cmd-alt-ctrl-shift-F19 for 5 seconds, prints when it fires, then unregisters.
//!
//!   cargo run -p windoz-macos --example hotkey               # press the combo yourself
//!   cargo run -p windoz-macos --example hotkey -- --self-test   # also posts a synthetic press
//!
//! Note: on macOS 26 synthetic CGEventPost key presses don't trigger Carbon hotkeys (verified
//! with a standalone Swift repro too), so `--self-test` usually reports 0 presses; press the
//! combo by hand to see `hotkey pressed`.

use std::time::{Duration, Instant};

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
};
use windoz_macos::{main_thread, Platform};
use windoz_types::{Effect, Hotkey, Modifiers, PlatformEvent};

/// kVK_F19
const KEY_F19: u16 = 0x50;
const HOTKEY_ID: u32 = 4242;

fn post_hyper_f19() {
    let flags = CGEventFlags::MaskCommand
        | CGEventFlags::MaskAlternate
        | CGEventFlags::MaskControl
        | CGEventFlags::MaskShift;
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
    for down in [true, false] {
        if let Some(ev) = CGEvent::new_keyboard_event(source.as_deref(), KEY_F19, down) {
            CGEvent::set_flags(Some(&ev), flags);
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&ev));
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "windoz_macos=info".into()),
        )
        .init();
    let self_test = std::env::args().any(|a| a == "--self-test");
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    windoz_macos::set_accessory_activation_policy();

    let (tx, rx) = crossbeam_channel::unbounded();
    let platform = Platform::start(tx);
    let hyper = Modifiers::CMD | Modifiers::ALT | Modifiers::CTRL | Modifiers::SHIFT;
    platform.apply(vec![Effect::RegisterHotkeys(vec![(
        HOTKEY_ID,
        Hotkey {
            key_code: KEY_F19,
            modifiers: hyper,
        },
    )])]);
    println!("registered cmd-alt-ctrl-shift-f19 for 5s (id {HOTKEY_ID})");

    let p = platform.clone();
    std::thread::spawn(move || {
        if self_test {
            std::thread::sleep(Duration::from_millis(500));
            println!("posting synthetic cmd-alt-ctrl-shift-f19");
            post_hyper_f19();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut presses = 0;
        while let Ok(ev) = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            if let PlatformEvent::Hotkey { id } = ev {
                presses += 1;
                println!("hotkey pressed: id {id}");
            }
        }
        p.apply(vec![Effect::RegisterHotkeys(Vec::new())]);
        println!("unregistered; {presses} press(es) seen");
        std::thread::sleep(Duration::from_millis(100));
        p.stop();
        main_thread::run_on_main(|| std::process::exit(0));
    });
    app.run();
}
