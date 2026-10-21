use gpui::{
    div, prelude::*, px, ClipboardItem, Context, FontWeight, ScrollHandle, SharedString, Window,
};

use super::{button, AppCallback, Theme, TITLEBAR_HEIGHT};

/// Scrollable monospace dump of the core model plus per-window Accessibility attributes.
pub struct DebugView {
    text: SharedString,
    loading: bool,
    on_refresh: AppCallback,
    scroll: ScrollHandle,
}

impl DebugView {
    pub fn new(on_refresh: AppCallback) -> Self {
        Self {
            text: SharedString::default(),
            loading: true,
            on_refresh,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn set_text(&mut self, text: String) {
        self.text = text.into();
        self.loading = false;
    }

    pub fn set_loading(&mut self) {
        self.loading = true;
    }
}

impl Render for DebugView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        let status = if self.loading {
            "Loading…".to_string()
        } else {
            format!("{} lines", self.text.lines().count())
        };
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
                    .items_center()
                    .justify_between()
                    .px(px(20.))
                    .pb(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Debug windows"))
                            .child(div().text_xs().text_color(theme.muted).child(SharedString::from(format!(
                                "Window tree, classification and Accessibility attributes · {status}"
                            )))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(button("copy", "Copy", &theme, false).on_click(cx.listener(|this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(this.text.to_string()));
                            })))
                            .child(button("refresh", "Refresh", &theme, true).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.loading = true;
                                    cx.notify();
                                    let refresh = this.on_refresh.clone();
                                    refresh(cx);
                                },
                            ))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .mx(px(20.))
                    .mb(px(20.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.code_bg)
                    .overflow_hidden()
                    .child(
                        div()
                            .id("debug-text")
                            .size_full()
                            .overflow_scroll()
                            .track_scroll(&self.scroll)
                            .p(px(12.))
                            .font_family("Menlo")
                            .text_xs()
                            .whitespace_nowrap()
                            .child(if self.text.is_empty() && !self.loading {
                                SharedString::from("(empty)")
                            } else {
                                self.text.clone()
                            }),
                    ),
            )
    }
}
