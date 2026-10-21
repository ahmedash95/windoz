//! Shows the windoz status item for a few seconds, updates its title, then removes it.
//!
//!   cargo run -p windoz-macos --example status_item
//!   STATUS_ITEM_SECS=30 cargo run -p windoz-macos --example status_item   # time to click it

use std::time::Duration;

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use windoz_macos::main_thread;
use windoz_macos::status_item::StatusItem;

thread_local! {
    static ITEM: std::cell::RefCell<Option<StatusItem>> = const { std::cell::RefCell::new(None) };
}

fn main() {
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    windoz_macos::set_accessory_activation_policy();
    let secs: u64 = std::env::var("STATUS_ITEM_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3);

    let item = StatusItem::new(Box::new(|action| println!("menu action: {action:?}")));
    item.set_status("1", true);
    println!("status item shown with title \"1\" (menu label: Disable)");
    ITEM.with(|i| *i.borrow_mut() = Some(item));

    main_thread::run_on_main_after(Duration::from_secs(1), || {
        ITEM.with(|i| {
            if let Some(item) = i.borrow().as_ref() {
                item.set_status("2 [service]", false);
                println!("status updated to \"2 [service]\" (menu label: Enable)");
                // Exercise the action target: toggle (0) and reload (2); index 1 is a separator.
                item.perform_menu_item(0);
                item.perform_menu_item(2);
            }
        });
    });
    main_thread::run_on_main_after(Duration::from_secs(secs), || {
        ITEM.with(|i| i.borrow_mut().take());
        println!("status item removed");
        std::process::exit(0);
    });
    app.run();
}
