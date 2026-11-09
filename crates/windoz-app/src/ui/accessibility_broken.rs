//! Shown when macOS Accessibility is broken: apps answer "which windows do you have?" with
//! themselves, so windoz can't see or move any window. A restart of the Mac fixes it; locking
//! and unlocking the screen may. Closes by itself when a later check finds it working.

use gpui::{div, prelude::*, px, Context, FontWeight, SharedString, Window};

use super::accessibility::step;
use super::{button, AppCallback, Theme, TITLEBAR_HEIGHT};

/// Apps named in the window before the rest are summarized as "and N more".
const NAMED_APPS: usize = 6;

pub struct AccessibilityBrokenView {
    apps: Vec<String>,
    on_quit: AppCallback,
}

impl AccessibilityBrokenView {
    pub fn new(apps: Vec<String>, on_quit: AppCallback) -> Self {
        Self { apps, on_quit }
    }

    pub fn set_apps(&mut self, apps: Vec<String>) {
        self.apps = apps;
    }
}

/// "Slack, Mail and Notes" / "A, B, C, D, E, F and 5 more".
fn app_list(apps: &[String]) -> String {
    let named = &apps[..apps.len().min(NAMED_APPS)];
    let rest = apps.len() - named.len();
    match (named, rest) {
        ([], _) => String::new(),
        ([only], 0) => only.clone(),
        (_, 0) => format!(
            "{} and {}",
            named[..named.len() - 1].join(", "),
            named[named.len() - 1]
        ),
        (_, n) => format!("{} and {n} more", named.join(", ")),
    }
}

impl Render for AccessibilityBrokenView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        let count = self.apps.len();
        let intro = format!(
            "windoz can't tile or move windows right now. When it asks macOS for your open windows, \
             {count} apps answer with themselves instead of their windows. This is a fault in macOS \
             Accessibility, not in your windoz settings."
        );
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
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("macOS stopped reporting windows"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted)
                            .child(SharedString::from(intro)),
                    )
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
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("How to fix it"),
                            )
                            .child(step(
                                "1",
                                "Lock your screen (Control-Command-Q), then unlock it. This has fixed a \
                                 similar macOS fault for some people, so it may help. windoz checks again \
                                 when you unlock and closes this window if it worked.",
                                &theme,
                            ))
                            .child(step(
                                "2",
                                "Still not working? Restart your Mac: Apple menu → Restart. A restart is \
                                 the fix known to work.",
                                &theme,
                            )),
                    )
                    .child(div().text_xs().text_color(theme.muted).child(
                        "This has been seen after macOS logged out without restarting, for example \
                         during an overnight update.",
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted)
                            .child(SharedString::from(format!(
                                "Affected: {}",
                                app_list(&self.apps)
                            ))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .px(px(24.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        button("quit", "Quit windoz", &theme, false).on_click(cx.listener(
                            |this, _, _, cx| {
                                let quit = this.on_quit.clone();
                                quit(cx);
                            },
                        )),
                    )
                    .child(
                        button("ok", "OK", &theme, true)
                            .on_click(cx.listener(|_, _, window, _| window.remove_window())),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::app_list;

    fn names(n: usize) -> Vec<String> {
        (1..=n).map(|i| format!("App{i}")).collect()
    }

    #[test]
    fn lists_few_apps_in_full() {
        assert_eq!(app_list(&names(1)), "App1");
        assert_eq!(app_list(&names(3)), "App1, App2 and App3");
        assert_eq!(app_list(&names(6)), "App1, App2, App3, App4, App5 and App6");
    }

    #[test]
    fn summarizes_many_apps() {
        assert_eq!(
            app_list(&names(11)),
            "App1, App2, App3, App4, App5, App6 and 5 more"
        );
        assert_eq!(app_list(&[]), "");
    }
}
