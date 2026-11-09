//! Opens every GPUI window with fake data: no platform, no window manager, no Accessibility.
//! `cargo run -p windoz-app --example ui_preview [errors|access|broken|debug|hud|mode|all]`
//! Quits by itself after `WINDOZ_PREVIEW_SECS` seconds (default 8).

use std::rc::Rc;
use std::time::Duration;

use gpui::{App, Application};
use windoz_app::ui::{self, AccessibilityHooks, ConfigErrorItem, HudContent};

fn main() {
    let which = std::env::args().nth(1).unwrap_or_else(|| "all".into());
    let secs: u64 = std::env::var("WINDOZ_PREVIEW_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8);

    Application::new().run(move |cx: &mut App| {
        let all = which == "all";
        if all || which == "errors" {
            ui::show_config_errors(
                cx,
                vec![
                    ConfigErrorItem {
                        key_path: "mode.main.binding.alt-q".into(),
                        message: "Unknown command 'focuss'. Did you mean 'focus'?".into(),
                    },
                    ConfigErrorItem {
                        key_path: "gaps.outer.left".into(),
                        message: "Expected an integer or a per-monitor array, got a string".into(),
                    },
                    ConfigErrorItem { key_path: "layout-presets".into(), message: "Unknown preset 'colum'".into() },
                    ConfigErrorItem { key_path: String::new(), message: "TOML parse error at line 42, column 7: expected `=`".into() },
                ],
                Some("~/.config/windoz/windoz.toml".into()),
                Rc::new(|_cx| println!("reload clicked")),
            );
        }
        if all || which == "access" {
            ui::show_accessibility_setup(
                cx,
                AccessibilityHooks {
                    is_trusted: Rc::new(|| false),
                    open_settings: Rc::new(|| println!("open settings clicked")),
                    on_granted: Rc::new(|_| println!("granted")),
                    on_quit: Rc::new(|cx| cx.quit()),
                },
            );
        }
        if all || which == "broken" {
            let apps = ["Activity Monitor", "Brave Browser", "cmux", "Google Chrome", "Mail", "Notion", "Rex Beta", "Slack", "ZenNotes", "Azure VPN Client", "Finder"];
            ui::show_accessibility_broken(cx, apps.iter().map(|s| s.to_string()).collect(), Rc::new(|cx| cx.quit()));
        }
        if all || which == "debug" {
            ui::show_debug_windows(
                cx,
                Rc::new(|cx| {
                    let mut text = String::from("workspace 1 (focused, visible on monitor 1 'Built-in Retina Display')\n");
                    text.push_str("└─ h_tiles  weight=1.0\n");
                    for (i, (app, title)) in
                        [("Ghostty", "~/Code/ash/windoz"), ("Zed", "windoz-app — main.rs"), ("Google Chrome", "GPUI docs")]
                            .iter()
                            .enumerate()
                    {
                        text.push_str(&format!(
                            "   ├─ window {} {app:<14} '{title}'  Tileable  frame=({}, 38, 700, 860)\n",
                            1000 + i,
                            10 + i * 710
                        ));
                    }
                    text.push_str("\nwindow 1000\n  AXRole: AXWindow\n  AXSubrole: AXStandardWindow\n  buttons: close, minimize, zoom, fullscreen\n  classification: Tileable (standard window with fullscreen button)\n");
                    ui::set_debug_text(cx, text);
                }),
            );
        }
        if all || which == "hud" {
            ui::show_hud(cx, HudContent::Volume { level: 65, muted: false });
        }
        if which == "mode" {
            ui::show_hud(cx, HudContent::Mode("service".into()));
        }
        if which == "hud-loop" {
            // Re-show the HUD every 500ms so a screenshot can catch it.
            cx.spawn(async move |cx| {
                for i in 0..20u8 {
                    let _ = cx.update(|cx| ui::show_hud(cx, HudContent::Volume { level: 40 + i, muted: false }));
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                }
            })
            .detach();
        }
        if let Ok(dir) = std::env::var("WINDOZ_PREVIEW_SNAPSHOT_DIR") {
            let delay: u64 =
                std::env::var("WINDOZ_PREVIEW_SNAPSHOT_MS").ok().and_then(|s| s.parse().ok()).unwrap_or(1500);
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_millis(delay)).await;
                let _ = cx.update(|cx| snapshot::capture_all(cx, &dir));
            })
            .detach();
        }
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(secs)).await;
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

/// Saves a PNG of each of this process's windows (own windows need no Screen Recording grant).
mod snapshot {
    use std::ffi::{c_void, CString};

    use gpui::App;
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        static CGRectNull: CGRect;
        fn CGWindowListCreateImage(
            bounds: CGRect,
            option: u32,
            window: u32,
            image_option: u32,
        ) -> *const c_void;
        fn CGImageRelease(image: *const c_void);
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(
            a: *const c_void,
            buf: *const u8,
            len: isize,
            dir: bool,
        ) -> *const c_void;
        fn CFStringCreateWithCString(a: *const c_void, s: *const i8, enc: u32) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }
    #[link(name = "ImageIO", kind = "framework")]
    extern "C" {
        fn CGImageDestinationCreateWithURL(
            url: *const c_void,
            ty: *const c_void,
            count: usize,
            opts: *const c_void,
        ) -> *const c_void;
        fn CGImageDestinationAddImage(
            dest: *const c_void,
            image: *const c_void,
            props: *const c_void,
        );
        fn CGImageDestinationFinalize(dest: *const c_void) -> bool;
    }

    pub fn capture_all(cx: &mut App, dir: &str) {
        let _ = std::fs::create_dir_all(dir);
        for (i, handle) in cx.windows().into_iter().enumerate() {
            let number = handle.update(cx, |_, window, _| {
                let Ok(h) = HasWindowHandle::window_handle(window) else {
                    return 0;
                };
                let RawWindowHandle::AppKit(a) = h.as_raw() else {
                    return 0;
                };
                let view = a.ns_view.as_ptr().cast::<AnyObject>();
                unsafe {
                    let w: *mut AnyObject = msg_send![view, window];
                    if w.is_null() {
                        return 0;
                    }
                    let n: isize = msg_send![w, windowNumber];
                    n as u32
                }
            });
            let Ok(number) = number else { continue };
            let path = format!("{dir}/window-{i}-{number}.png");
            // SAFETY: CoreFoundation/ImageIO calls with valid arguments; every created object is released.
            unsafe {
                // kCGWindowListOptionIncludingWindow, kCGWindowImageBoundsIgnoreFraming | BestResolution
                let image = CGWindowListCreateImage(CGRectNull, 1 << 3, number, 1 | (1 << 3));
                if image.is_null() {
                    eprintln!("snapshot: no image for window {number}");
                    continue;
                }
                let url = CFURLCreateFromFileSystemRepresentation(
                    std::ptr::null(),
                    path.as_ptr(),
                    path.len() as isize,
                    false,
                );
                let ty_c = CString::new("public.png").unwrap_or_default();
                let ty = CFStringCreateWithCString(std::ptr::null(), ty_c.as_ptr(), 0x0800_0100);
                let dest = CGImageDestinationCreateWithURL(url, ty, 1, std::ptr::null());
                if !dest.is_null() {
                    CGImageDestinationAddImage(dest, image, std::ptr::null());
                    let ok = CGImageDestinationFinalize(dest);
                    println!("snapshot: {path} ok={ok}");
                    CFRelease(dest);
                }
                CFRelease(ty);
                CFRelease(url);
                CGImageRelease(image);
            }
        }
    }
}
