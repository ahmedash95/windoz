use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    canvas, div, prelude::*, px, Bounds, Context, FontWeight, Pixels, SharedString, Window,
};
use windoz_macos::drag_icon::AppIconDrag;

use super::{button, AppCallback, Theme, TITLEBAR_HEIGHT};

/// Wiring for the Accessibility setup window.
#[derive(Clone)]
pub struct AccessibilityHooks {
    /// `AXIsProcessTrusted` without prompting.
    pub is_trusted: Rc<dyn Fn() -> bool>,
    /// Open System Settings → Privacy & Security → Accessibility.
    pub open_settings: Rc<dyn Fn()>,
    /// Called once permission is granted, after the window closed.
    pub on_granted: AppCallback,
    /// "Quit windoz" button.
    pub on_quit: AppCallback,
}

pub struct AccessibilityView {
    hooks: AccessibilityHooks,
    ticks: usize,
    /// Native draggable app icon laid over the drag tile (GPUI can't drag to other apps).
    drag: Rc<RefCell<Option<AppIconDrag>>>,
}

impl AccessibilityView {
    pub fn new(hooks: AccessibilityHooks, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let granted = this.update(cx, |view, cx| {
                view.ticks += 1;
                cx.notify();
                (view.hooks.is_trusted)().then(|| view.hooks.on_granted.clone())
            });
            match granted {
                Ok(Some(on_granted)) => {
                    let _ = cx.update(|cx| {
                        super::close_accessibility_setup(cx);
                        on_granted(cx);
                    });
                    break;
                }
                Ok(None) => {}
                Err(_) => break, // window closed
            }
        })
        .detach();
        Self {
            hooks,
            ticks: 0,
            drag: Rc::new(RefCell::new(None)),
        }
    }
}

/// GPUI's NSView for `window`, for overlaying native views.
fn native_view(window: &Window) -> Option<*mut std::ffi::c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::AppKit(appkit) => Some(appkit.ns_view.as_ptr()),
        _ => None,
    }
}

/// Empty slot the native icon view is placed over, following the slot's layout bounds.
fn icon_slot(drag: Rc<RefCell<Option<AppIconDrag>>>, size: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            let mut slot = drag.borrow_mut();
            if slot.is_none() {
                *slot = native_view(window).and_then(AppIconDrag::attach);
            }
            if let Some(view) = slot.as_ref() {
                view.set_frame(windoz_types::Rect::new(
                    f64::from(f32::from(bounds.origin.x)),
                    f64::from(f32::from(bounds.origin.y)),
                    f64::from(f32::from(bounds.size.width)),
                    f64::from(f32::from(bounds.size.height)),
                ));
            }
        },
    )
    .flex_none()
    .size(size)
}

fn drag_tile(drag: Rc<RefCell<Option<AppIconDrag>>>, theme: &Theme) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .p(px(14.))
        .rounded(px(10.))
        .border_1()
        .border_dashed()
        .border_color(theme.accent)
        .bg(theme.surface)
        .child(icon_slot(drag, px(64.)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .gap(px(4.))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Drag windoz into the Accessibility list"),
                )
                .child(div().text_xs().text_color(theme.muted).child(
                    "Open System Settings, then drag this icon onto the list of apps. \
                     Already listed? Just turn it on.",
                )),
        )
}

pub(super) fn step(n: &'static str, text: &'static str, theme: &Theme) -> impl IntoElement {
    div()
        .flex()
        .gap(px(10.))
        .items_start()
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(20.))
                .rounded_full()
                .bg(theme.accent)
                .text_color(theme.on_accent)
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .child(n),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_sm()
                .text_color(theme.text)
                .child(text),
        )
}

impl Render for AccessibilityView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        let dots = ".".repeat(self.ticks % 3 + 1);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg)
            .text_color(theme.text)
            .font_family(".SystemUIFont")
            .pt(TITLEBAR_HEIGHT)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap(px(14.))
                    .px(px(24.))
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("windoz needs Accessibility access"))
                    .child(div().text_sm().text_color(theme.muted).child(
                        "windoz tiles windows by moving and resizing them through the macOS Accessibility API. \
                         It can't manage anything until you allow it.",
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .p(px(14.))
                            .rounded(px(10.))
                            .bg(theme.surface)
                            .border_1()
                            .border_color(theme.border)
                            .child(step("1", "Click Open System Settings below.", &theme))
                            .child(step(
                                "2",
                                "Drag the windoz icon below into Privacy & Security → Accessibility, or turn windoz on if it's listed.",
                                &theme,
                            ))
                            .child(step("3", "Come back here. windoz starts on its own once access is granted.", &theme)),
                    )
                    .child(drag_tile(self.drag.clone(), &theme))
                    .child(div().text_xs().text_color(theme.muted).child(
                        "Already listed and turned on? A rebuilt app with a different signature isn't recognized: \
                         remove windoz with − and add it again.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(24.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted)
                            .child(SharedString::from(format!("Waiting for permission{dots}"))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(button("quit", "Quit windoz", &theme, false).on_click(cx.listener(
                                |this, _, _, cx| {
                                    let quit = this.hooks.on_quit.clone();
                                    quit(cx);
                                },
                            )))
                            .child(button("open-settings", "Open System Settings", &theme, true).on_click(
                                cx.listener(|this, _, _, _| (this.hooks.open_settings)()),
                            )),
                    ),
            )
    }
}
