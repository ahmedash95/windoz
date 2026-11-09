//! GPUI windows: config errors, Accessibility setup, broken Accessibility, volume/mode HUD,
//! debug-windows viewer.
//!
//! This module only depends on GPUI. The app wires it to the core and the platform through
//! callbacks, which lets `examples/ui_preview.rs` open every window with fake data.

mod accessibility;
mod accessibility_broken;
mod config_errors;
mod debug_view;
mod hud;
pub mod theme;

use std::rc::Rc;

use gpui::{
    div, point, prelude::*, px, App, Bounds, Div, ElementId, Global, Pixels, SharedString, Size,
    Stateful, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};

pub use accessibility::{AccessibilityHooks, AccessibilityView};
pub use accessibility_broken::AccessibilityBrokenView;
pub use config_errors::{ConfigErrorItem, ConfigErrorView};
pub use debug_view::DebugView;
pub use hud::{HudContent, HudView};
pub use theme::Theme;

/// Callback run on the main thread with the GPUI app.
pub type AppCallback = Rc<dyn Fn(&mut App)>;

/// Handles of the windows that are currently open (one of each kind).
#[derive(Default)]
pub struct UiState {
    config_errors: Option<WindowHandle<ConfigErrorView>>,
    debug: Option<WindowHandle<DebugView>>,
    accessibility: Option<WindowHandle<AccessibilityView>>,
    accessibility_broken: Option<WindowHandle<AccessibilityBrokenView>>,
    hud: Option<WindowHandle<HudView>>,
    hud_generation: u64,
}

impl Global for UiState {}

fn state(cx: &mut App) -> &mut UiState {
    if !cx.has_global::<UiState>() {
        cx.set_global(UiState::default());
    }
    cx.global_mut::<UiState>()
}

/// Options for a regular, titled utility window centered on the main display.
fn dialog_options(title: &str, size: Size<Pixels>, cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size, cx))),
        titlebar: Some(TitlebarOptions {
            title: Some(SharedString::from(title.to_string())),
            appears_transparent: true,
            traffic_light_position: Some(point(px(12.), px(12.))),
        }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: true,
        is_minimizable: false,
        window_min_size: Some(Size {
            width: px(360.),
            height: px(220.),
        }),
        ..Default::default()
    }
}

/// Height of the transparent title bar area the content must leave free.
pub(crate) const TITLEBAR_HEIGHT: Pixels = px(34.);

/// A small rounded button. Attach `.on_click(...)` to it.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: &Theme,
    primary: bool,
) -> Stateful<Div> {
    let (bg, hover, fg, border) = if primary {
        (
            theme.accent,
            theme.accent_hover,
            theme.on_accent,
            theme.accent,
        )
    } else {
        (theme.surface, theme.surface_hover, theme.text, theme.border)
    };
    div()
        .id(id.into())
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px(px(14.))
        .rounded(px(7.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .text_sm()
        .font_weight(gpui::FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(label.into())
}

// ---------------------------------------------------------------------------------------------
// Config errors

/// Open the config error window, or replace the errors shown in the open one.
pub fn show_config_errors(
    cx: &mut App,
    errors: Vec<ConfigErrorItem>,
    config_path: Option<String>,
    on_reload: AppCallback,
) {
    if let Some(handle) = state(cx).config_errors {
        let updated = handle.update(cx, |view, window, cx| {
            view.set_errors(errors.clone(), config_path.clone());
            window.activate_window();
            cx.notify();
        });
        if updated.is_ok() {
            cx.activate(true);
            return;
        }
    }
    let opts = dialog_options("windoz: config errors", gpui::size(px(640.), px(420.)), cx);
    match cx.open_window(opts, |_, cx| {
        cx.new(|_| ConfigErrorView::new(errors, config_path, on_reload))
    }) {
        Ok(handle) => {
            state(cx).config_errors = Some(handle);
            cx.activate(true);
        }
        Err(e) => tracing::error!("can't open the config error window: {e:#}"),
    }
}

/// Close the config error window (after a successful reload).
pub fn close_config_errors(cx: &mut App) {
    if let Some(handle) = state(cx).config_errors.take() {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

// ---------------------------------------------------------------------------------------------
// Debug windows viewer

/// Open (or focus) the debug-windows viewer and ask for fresh text via `on_refresh`.
pub fn show_debug_windows(cx: &mut App, on_refresh: AppCallback) {
    if let Some(handle) = state(cx).debug {
        let ok = handle.update(cx, |view, window, cx| {
            view.set_loading();
            window.activate_window();
            cx.notify();
        });
        if ok.is_ok() {
            cx.activate(true);
            on_refresh(cx);
            return;
        }
    }
    let opts = dialog_options("windoz: debug windows", gpui::size(px(900.), px(640.)), cx);
    let refresh = on_refresh.clone();
    match cx.open_window(opts, |_, cx| cx.new(|_| DebugView::new(refresh))) {
        Ok(handle) => {
            state(cx).debug = Some(handle);
            cx.activate(true);
            on_refresh(cx);
        }
        Err(e) => tracing::error!("can't open the debug windows viewer: {e:#}"),
    }
}

/// Replace the text of the debug viewer, if it's open.
pub fn set_debug_text(cx: &mut App, text: String) {
    if let Some(handle) = state(cx).debug {
        let ok = handle.update(cx, |view, _, cx| {
            view.set_text(text);
            cx.notify();
        });
        if ok.is_err() {
            state(cx).debug = None;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Accessibility setup

/// Open the Accessibility explainer. It polls `hooks.is_trusted` every second and calls
/// `hooks.on_granted` (after closing itself) once permission is granted.
pub fn show_accessibility_setup(cx: &mut App, hooks: AccessibilityHooks) {
    if let Some(handle) = state(cx).accessibility {
        if handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
        {
            cx.activate(true);
            return;
        }
    }
    let opts = dialog_options(
        "windoz: Accessibility access",
        gpui::size(px(560.), px(520.)),
        cx,
    );
    match cx.open_window(opts, |_, cx| cx.new(|cx| AccessibilityView::new(hooks, cx))) {
        Ok(handle) => {
            state(cx).accessibility = Some(handle);
            cx.activate(true);
        }
        Err(e) => tracing::error!("can't open the Accessibility setup window: {e:#}"),
    }
}

pub(crate) fn close_accessibility_setup(cx: &mut App) {
    if let Some(handle) = state(cx).accessibility.take() {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

// ---------------------------------------------------------------------------------------------
// Broken macOS Accessibility

/// Explain that macOS Accessibility is broken (apps list themselves instead of their windows)
/// and that a restart fixes it. Updates the window if it's already open.
pub fn show_accessibility_broken(cx: &mut App, apps: Vec<String>, on_quit: AppCallback) {
    if let Some(handle) = state(cx).accessibility_broken {
        let updated = handle.update(cx, |view, window, cx| {
            view.set_apps(apps.clone());
            window.activate_window();
            cx.notify();
        });
        if updated.is_ok() {
            cx.activate(true);
            return;
        }
    }
    let mut opts = dialog_options(
        "windoz: macOS isn't reporting windows",
        gpui::size(px(540.), px(550.)),
        cx,
    );
    // A fixed-size alert; window managers float windows that can't be resized.
    opts.is_resizable = false;
    match cx.open_window(opts, |_, cx| {
        cx.new(|_| AccessibilityBrokenView::new(apps, on_quit))
    }) {
        Ok(handle) => {
            state(cx).accessibility_broken = Some(handle);
            cx.activate(true);
        }
        Err(e) => tracing::error!("can't open the broken Accessibility window: {e:#}"),
    }
}

/// Close the broken-Accessibility window (Accessibility works again).
pub fn close_accessibility_broken(cx: &mut App) {
    if let Some(handle) = state(cx).accessibility_broken.take() {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

// ---------------------------------------------------------------------------------------------
// HUD

const HUD_SIZE: Size<Pixels> = Size {
    width: px(300.),
    height: px(76.),
};
const HUD_VISIBLE: std::time::Duration = std::time::Duration::from_millis(1100);

/// Show the HUD (top-center of the main display) and hide it again after about a second.
/// Repeated calls update the visible HUD and restart the timer.
pub fn show_hud(cx: &mut App, content: HudContent) {
    let st = state(cx);
    st.hud_generation += 1;
    let generation = st.hud_generation;
    let existing = st.hud;

    let reused = existing
        .map(|handle| {
            handle
                .update(cx, |view, _, cx| {
                    view.set_content(content.clone());
                    cx.notify();
                })
                .is_ok()
        })
        .unwrap_or(false);

    if !reused {
        let Some(display) = cx.primary_display() else {
            tracing::warn!("no display for the HUD");
            return;
        };
        let screen = display.bounds();
        let origin = point(
            screen.origin.x + (screen.size.width - HUD_SIZE.width) / 2.,
            screen.origin.y + px(96.),
        );
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin,
                size: HUD_SIZE,
            })),
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            display_id: Some(display.id()),
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        match cx.open_window(opts, |window, cx| {
            make_overlay(window);
            cx.new(|_| HudView::new(content))
        }) {
            Ok(handle) => state(cx).hud = Some(handle),
            Err(e) => {
                tracing::error!("can't open the HUD: {e:#}");
                return;
            }
        }
    }

    cx.spawn(async move |cx| {
        cx.background_executor().timer(HUD_VISIBLE).await;
        let _ = cx.update(|cx| {
            let st = state(cx);
            if st.hud_generation != generation {
                return;
            }
            if let Some(handle) = st.hud.take() {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        });
    })
    .detach();
}

/// Make a GPUI PopUp window behave like a HUD: click-through, no traffic lights, no shadow.
/// GPUI has no options for these, so they're set on the NSWindow directly.
fn make_overlay(window: &Window) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        tracing::warn!("HUD: no native window handle");
        return;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return;
    };
    let view = appkit.ns_view.as_ptr().cast::<AnyObject>();
    // SAFETY: `view` is GPUI's live NSView for this window, and these are plain AppKit setters
    // called on the main thread (window creation runs there).
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        if ns_window.is_null() {
            return;
        }
        let _: () = msg_send![ns_window, setIgnoresMouseEvents: true];
        let _: () = msg_send![ns_window, setHasShadow: false];
        for button in 0usize..3 {
            // NSWindowCloseButton, NSWindowMiniaturizeButton, NSWindowZoomButton
            let b: *mut AnyObject = msg_send![ns_window, standardWindowButton: button];
            if !b.is_null() {
                let _: () = msg_send![b, setHidden: true];
            }
        }
    }
}
