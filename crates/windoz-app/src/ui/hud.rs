use gpui::{div, prelude::*, px, relative, Context, FontWeight, SharedString, Window};

use super::Theme;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HudContent {
    /// Output volume 0..=100 and mute state.
    Volume { level: u8, muted: bool },
    /// Binding mode that just became active.
    Mode(String),
}

pub struct HudView {
    content: HudContent,
}

impl HudView {
    pub fn new(content: HudContent) -> Self {
        Self { content }
    }

    pub fn set_content(&mut self, content: HudContent) {
        self.content = content;
    }
}

impl Render for HudView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        let panel = div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(8.))
            .px(px(18.))
            .rounded(px(16.))
            .bg(theme.hud_bg)
            .border_1()
            .border_color(theme.hud_border)
            .text_color(theme.hud_text)
            .font_family(".SystemUIFont");

        let body = match &self.content {
            HudContent::Volume { level, muted } => {
                let level = (*level).min(100);
                let label = if *muted {
                    "Muted".to_string()
                } else {
                    format!("{level}%")
                };
                let fill = if *muted {
                    theme.hud_track
                } else {
                    theme.hud_text
                };
                panel
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_sm()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Volume"))
                            .child(div().opacity(0.75).child(SharedString::from(label))),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(theme.hud_track)
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(fill)
                                    .w(relative(f32::from(level) / 100.)),
                            ),
                    )
            }
            HudContent::Mode(mode) => panel
                .items_center()
                .gap(px(2.))
                .child(div().text_xs().opacity(0.7).child("Mode"))
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(SharedString::from(mode.clone())),
                ),
        };

        // Transparent window: the rounded panel is the only thing drawn.
        div().size_full().p(px(4.)).child(body)
    }
}
