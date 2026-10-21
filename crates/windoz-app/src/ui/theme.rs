//! Light/dark palette for the GPUI windows. Follows the window's effective appearance.

use gpui::{rgb, rgba, Hsla, Window, WindowAppearance};

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub is_dark: bool,
    pub bg: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub on_accent: Hsla,
    pub danger: Hsla,
    pub code_bg: Hsla,
    pub hud_bg: Hsla,
    pub hud_border: Hsla,
    pub hud_text: Hsla,
    pub hud_track: Hsla,
}

impl Theme {
    pub fn for_appearance(appearance: WindowAppearance) -> Theme {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Theme::dark(),
            WindowAppearance::Light | WindowAppearance::VibrantLight => Theme::light(),
        }
    }

    pub fn of(window: &Window) -> Theme {
        Theme::for_appearance(window.appearance())
    }

    pub fn dark() -> Theme {
        Theme {
            is_dark: true,
            bg: rgb(0x1c1c1e).into(),
            surface: rgb(0x2c2c2e).into(),
            surface_hover: rgb(0x3a3a3c).into(),
            border: rgb(0x3d3d40).into(),
            text: rgb(0xf2f2f7).into(),
            muted: rgb(0x98989f).into(),
            accent: rgb(0x0a84ff).into(),
            accent_hover: rgb(0x409cff).into(),
            on_accent: rgb(0xffffff).into(),
            danger: rgb(0xff6961).into(),
            code_bg: rgb(0x141416).into(),
            hud_bg: rgba(0x1c1c1eeb).into(),
            hud_border: rgba(0xffffff26).into(),
            hud_text: rgb(0xf2f2f7).into(),
            hud_track: rgba(0xffffff33).into(),
        }
    }

    pub fn light() -> Theme {
        Theme {
            is_dark: false,
            bg: rgb(0xf5f5f7).into(),
            surface: rgb(0xffffff).into(),
            surface_hover: rgb(0xebebf0).into(),
            border: rgb(0xd2d2d7).into(),
            text: rgb(0x1d1d1f).into(),
            muted: rgb(0x6e6e73).into(),
            accent: rgb(0x007aff).into(),
            accent_hover: rgb(0x0062cc).into(),
            on_accent: rgb(0xffffff).into(),
            danger: rgb(0xd70015).into(),
            code_bg: rgb(0xfbfbfd).into(),
            hud_bg: rgba(0xf6f6f8eb).into(),
            hud_border: rgba(0x0000001f).into(),
            hud_text: rgb(0x1d1d1f).into(),
            hud_track: rgba(0x00000026).into(),
        }
    }
}
