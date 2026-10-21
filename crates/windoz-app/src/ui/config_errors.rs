use gpui::{div, prelude::*, px, Context, FontWeight, ScrollHandle, SharedString, Window};

use super::{button, AppCallback, Theme, TITLEBAR_HEIGHT};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigErrorItem {
    /// TOML key path, e.g. `mode.main.binding.alt-q`. Empty for file-level errors.
    pub key_path: String,
    pub message: String,
}

pub struct ConfigErrorView {
    errors: Vec<ConfigErrorItem>,
    config_path: Option<String>,
    on_reload: AppCallback,
    reloading: bool,
    scroll: ScrollHandle,
}

impl ConfigErrorView {
    pub fn new(
        errors: Vec<ConfigErrorItem>,
        config_path: Option<String>,
        on_reload: AppCallback,
    ) -> Self {
        Self {
            errors,
            config_path,
            on_reload,
            reloading: false,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn set_errors(&mut self, errors: Vec<ConfigErrorItem>, config_path: Option<String>) {
        self.errors = errors;
        if config_path.is_some() {
            self.config_path = config_path;
        }
        self.reloading = false;
    }
}

impl Render for ConfigErrorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        let count = self.errors.len();
        let title = if count == 1 {
            "1 config error".to_string()
        } else {
            format!("{count} config errors")
        };
        let subtitle = match &self.config_path {
            Some(p) => {
                format!("{p}\nwindoz keeps the previous config until this file loads cleanly.")
            }
            None => "windoz keeps the previous config until the file loads cleanly.".to_string(),
        };

        let items = self.errors.iter().enumerate().map(|(i, e)| {
            let key = if e.key_path.is_empty() {
                "(file)".to_string()
            } else {
                e.key_path.clone()
            };
            div()
                .id(("config-error", i))
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(12.))
                .rounded(px(8.))
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .font_family("Menlo")
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.danger)
                        .child(SharedString::from(key)),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.text)
                        .child(SharedString::from(e.message.clone())),
                )
        });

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
                    .gap(px(4.))
                    .px(px(20.))
                    .pb(px(12.))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_xs().text_color(theme.muted).child(subtitle)),
            )
            .child(
                div()
                    .id("config-error-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(px(20.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .pb(px(8.))
                            .children(items),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .px(px(20.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        button("close", "Close", &theme, false)
                            .on_click(cx.listener(|_, _, window, _| window.remove_window())),
                    )
                    .child(
                        button(
                            "reload",
                            if self.reloading {
                                "Reloading…"
                            } else {
                                "Reload"
                            },
                            &theme,
                            true,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reloading = true;
                            cx.notify();
                            let reload = this.on_reload.clone();
                            reload(cx);
                        })),
                    ),
            )
    }
}
