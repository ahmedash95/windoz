//! Window classification: Tileable / Dialog / Popup.
//!
//! Ported from AeroSpace (MIT), Sources/AppBundle/model/AxUiElementWindowType.swift and
//! Sources/AppBundle/model/KnownBundleId.swift. Copyright (c) 2023 Nikita Bobko.
//!
//! The logic is pure: the app thread reads the attributes into [`AxWindowAttrs`] and calls
//! [`classify`]. Tests replay AeroSpace's recorded `axDumps` through the same function.
//!
//! Tri-state semantics matter here: Swift compares optionals (`nil == false` is false), so every
//! attribute that may be missing is an `Option`.

use windoz_types::{WindowId, WindowKind};

/// Presence of a window button (close / fullscreen / zoom / minimize) and its `AXEnabled` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ButtonAttrs {
    pub enabled: Option<bool>,
}

/// Attributes of one AX window element, as needed by the heuristics.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AxWindowAttrs {
    pub subrole: Option<String>,
    pub title: Option<String>,
    pub identifier: Option<String>,
    pub focused: Option<bool>,
    pub main: Option<bool>,
    pub close_button: Option<ButtonAttrs>,
    pub fullscreen_button: Option<ButtonAttrs>,
    pub zoom_button: Option<ButtonAttrs>,
    pub minimize_button: Option<ButtonAttrs>,
    /// `_AXUIElementGetWindow` of this element
    pub window_id: Option<WindowId>,
    /// Window id of the app element's `AXFocusedWindow`
    pub app_focused_window_id: Option<WindowId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivationPolicy {
    Regular,
    Accessory,
    Prohibited,
}

/// CGWindowList `kCGWindowLayer`, as AeroSpace's `MacOsWindowLevel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowLevel {
    Normal,
    AlwaysOnTop,
    Other(i64),
}

impl WindowLevel {
    pub fn from_layer(layer: i64) -> Self {
        match layer {
            0 => WindowLevel::Normal,
            3 => WindowLevel::AlwaysOnTop,
            other => WindowLevel::Other(other),
        }
    }
}

/// Bundle ids with special handling. Ported from AeroSpace (MIT), KnownBundleId.swift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownApp {
    OnePassword,
    ActivityMonitor,
    Alacritty,
    BraveBrowser,
    Chrome,
    CleanShotX,
    Codex,
    Emacs,
    Finder,
    Ghostty,
    Gimp,
    IPhoneSimulator,
    ITerm2,
    Kitty,
    Outlook,
    PhotoBooth,
    Qutebrowser,
    ScreenStudio,
    Slack,
    Steam,
    WezTerm,
    WisprFlow,
    Xcode,
    ZenBrowser,
    Zoom,
    Firefox,
    FirefoxDeveloperEdition,
    FirefoxNightly,
    VsCode,
    VsCodium,
}

impl KnownApp {
    pub fn from_bundle_id(id: &str) -> Option<KnownApp> {
        use KnownApp::*;
        Some(match id {
            "com.1password.1password" => OnePassword,
            "com.apple.ActivityMonitor" => ActivityMonitor,
            "org.alacritty" => Alacritty,
            "com.brave.Browser" => BraveBrowser,
            "com.google.Chrome" => Chrome,
            "pl.maketheweb.cleanshotx" => CleanShotX,
            "com.openai.codex" => Codex,
            "org.gnu.Emacs" => Emacs,
            "com.apple.finder" => Finder,
            "com.mitchellh.ghostty" => Ghostty,
            "org.gimp.gimp-2.10" => Gimp,
            "com.apple.iphonesimulator" => IPhoneSimulator,
            "com.googlecode.iterm2" => ITerm2,
            "net.kovidgoyal.kitty" => Kitty,
            "com.microsoft.Outlook" => Outlook,
            "com.apple.PhotoBooth" => PhotoBooth,
            "org.qutebrowser.qutebrowser" => Qutebrowser,
            "com.timpler.screenstudio" => ScreenStudio,
            "com.tinyspeck.slackmacgap" => Slack,
            "com.valvesoftware.steam.helper" => Steam,
            "com.github.wez.wezterm" => WezTerm,
            "com.electron.wispr-flow" => WisprFlow,
            "com.apple.dt.Xcode" => Xcode,
            "app.zen-browser.zen" => ZenBrowser,
            "us.zoom.xos" => Zoom,
            "org.mozilla.firefox" => Firefox,
            "org.mozilla.firefoxdeveloperedition" => FirefoxDeveloperEdition,
            "org.mozilla.nightly" => FirefoxNightly,
            "com.microsoft.VSCode" => VsCode,
            "com.vscodium" => VsCodium,
            _ => return None,
        })
    }

    pub fn is_firefox(self) -> bool {
        matches!(
            self,
            KnownApp::Firefox
                | KnownApp::FirefoxDeveloperEdition
                | KnownApp::FirefoxNightly
                | KnownApp::ZenBrowser
        )
    }

    pub fn is_vscode(self) -> bool {
        matches!(self, KnownApp::VsCode | KnownApp::VsCodium)
    }
}

/// Everything the heuristics look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassifyInput<'a> {
    pub attrs: &'a AxWindowAttrs,
    pub bundle_id: Option<&'a str>,
    pub activation_policy: ActivationPolicy,
    pub window_level: Option<WindowLevel>,
}

/// Classification result plus a short human-readable reason (shown by `debug-windows`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub kind: WindowKind,
    pub reason: String,
}

pub const AX_STANDARD_WINDOW: &str = "AXStandardWindow";
pub const AX_DIALOG: &str = "AXDialog";
pub const AX_FLOATING_WINDOW: &str = "AXFloatingWindow";

fn enabled(b: Option<ButtonAttrs>) -> Option<bool> {
    b.and_then(|b| b.enabled)
}

/// Ported from AeroSpace (MIT), AxUiElementWindowType.swift (`getWindowType`).
pub fn classify(input: &ClassifyInput<'_>) -> Classification {
    let id = input.bundle_id.and_then(KnownApp::from_bundle_id);
    if let Err(reason) = is_window_heuristic(input, id) {
        return Classification {
            kind: WindowKind::Popup,
            reason,
        };
    }
    match is_dialog_heuristic(input.attrs, id, input.window_level) {
        Some(reason) => Classification {
            kind: WindowKind::Dialog,
            reason,
        },
        None => Classification {
            kind: WindowKind::Tileable,
            reason: "regular window".into(),
        },
    }
}

/// `Some(reason)` when the window should float by default.
/// Ported from AeroSpace (MIT), AxUiElementWindowType.swift (`isDialogHeuristic`).
pub fn is_dialog_heuristic(
    a: &AxWindowAttrs,
    id: Option<KnownApp>,
    level: Option<WindowLevel>,
) -> Option<String> {
    // Note: a lot of windows don't have a title on startup, so don't rely on the title.
    if id == Some(KnownApp::OnePassword) && level != Some(WindowLevel::Normal) {
        return Some("1Password non-normal window level".into());
    }
    if id == Some(KnownApp::IPhoneSimulator) {
        return Some("iPhone Simulator always floats".into());
    }
    // Chrome cmd-f, login screen, Xcode "Build succeeded", IntelliJ popups, native file
    // picker (AXDialog). Minimized windows / windows of hidden apps report AXDialog too.
    // qutebrowser's regular window is AXDialog when decorations are disabled.
    if a.subrole.as_deref() != Some(AX_STANDARD_WINDOW) && id != Some(KnownApp::Qutebrowser) {
        return Some(format!("subrole {:?} is not AXStandardWindow", a.subrole));
    }
    // Firefox Picture in Picture has no minimize button.
    if id.is_some_and(KnownApp::is_firefox) && enabled(a.minimize_button) != Some(true) {
        return Some("Firefox window without enabled minimize button".into());
    }
    if id == Some(KnownApp::PhotoBooth) {
        return Some("Photo Booth always floats".into());
    }
    if id == Some(KnownApp::Ghostty) {
        let r = enabled(a.fullscreen_button) != Some(true) && enabled(a.close_button) == Some(true);
        return r.then(|| "Ghostty window without fullscreen button".into());
    }
    // Float windows without an enabled fullscreen button: such windows aren't designed to be
    // big (IntelliJ dialogs, Finder copy dialog, System Settings, About this Mac, Calculator…).
    let exempt = matches!(
        id,
        Some(
            KnownApp::Gimp
                | KnownApp::Chrome
                | KnownApp::ActivityMonitor
                | KnownApp::Alacritty
                | KnownApp::Kitty
                | KnownApp::WezTerm
                | KnownApp::Qutebrowser
                | KnownApp::ITerm2
                | KnownApp::Emacs
                | KnownApp::Steam
        )
    ) || id.is_some_and(KnownApp::is_vscode);
    if enabled(a.fullscreen_button) != Some(true) && !exempt {
        return Some("no enabled fullscreen button".into());
    }
    None
}

/// `Ok(())` when the element is a real window, `Err(reason)` for popups.
/// Ported from AeroSpace (MIT), AxUiElementWindowType.swift (`isWindowHeuristic`).
pub fn is_window_heuristic(input: &ClassifyInput<'_>, id: Option<KnownApp>) -> Result<(), String> {
    let a = input.attrs;
    let rolled_out_level_check = matches!(
        id,
        Some(
            KnownApp::Slack
                | KnownApp::Chrome
                | KnownApp::BraveBrowser
                | KnownApp::ScreenStudio
                | KnownApp::CleanShotX
                | KnownApp::ITerm2
                | KnownApp::Outlook
                | KnownApp::Codex
                | KnownApp::WisprFlow
        )
    ) || id.is_some_and(KnownApp::is_firefox);
    if input.window_level != Some(WindowLevel::Normal) && rolled_out_level_check {
        return Err(format!(
            "window level {:?} is not normal",
            input.window_level
        ));
    }
    // Ghostty quick terminal manages its own position and size.
    if id == Some(KnownApp::Ghostty)
        && a.identifier.as_deref() == Some("com.mitchellh.ghostty.quickTerminal")
    {
        return Err("Ghostty quick terminal".into());
    }
    if id == Some(KnownApp::Xcode) && a.identifier.as_deref() == Some("open_quickly") {
        return Err("Xcode Open Quickly".into());
    }
    if id == Some(KnownApp::ITerm2) && a.fullscreen_button.is_none() {
        return Err("iTerm2 window without fullscreen button (hotkey window)".into());
    }
    if input.activation_policy == ActivationPolicy::Accessory
        && a.close_button.is_none()
        && id != Some(KnownApp::Steam)
    {
        return Err("accessory app window without close button".into());
    }
    // Emacs child frames (posframes, corfu completion popups).
    if id == Some(KnownApp::Emacs) && a.subrole.as_deref() == Some(AX_FLOATING_WINDOW) {
        return Err("Emacs child frame".into());
    }
    if !id.is_some_and(KnownApp::is_firefox) {
        return is_window_heuristic_old(a, id);
    }
    // Filter out weird popups: AXWindows without any buttons (tooltips, context menus, the
    // screen-share "pill"), while keeping file pickers, image viewers, Quick Look, and Firefox
    // non-native fullscreen video.
    let is_window = a.close_button.is_some()
        || a.fullscreen_button.is_some()
        || a.zoom_button.is_some()
        || a.minimize_button.is_some()
        || a.focused == Some(true)
        || a.main == Some(true)
        || (a.app_focused_window_id.is_some() && a.app_focused_window_id == a.window_id)
        || a.subrole.as_deref() == Some(AX_STANDARD_WINDOW);
    if is_window {
        Ok(())
    } else {
        Err("no buttons, not focused, not a standard window".into())
    }
}

/// Ported from AeroSpace (MIT), AxUiElementWindowType.swift (`isWindowHeuristicOld`).
fn is_window_heuristic_old(a: &AxWindowAttrs, id: Option<KnownApp>) -> Result<(), String> {
    let subrole = a.subrole.as_deref();
    let title = a.title.as_deref().unwrap_or("");
    // Swift: `axApp.focusedWindow?.windowId != containingWindowId()` compares optionals.
    let app_focus_is_not_this = a.app_focused_window_id != a.window_id;
    if a.close_button.is_none()
        && a.fullscreen_button.is_none()
        && a.zoom_button.is_none()
        && a.minimize_button.is_none()
        && a.focused == Some(false)
        && a.main == Some(false)
        && app_focus_is_not_this
        && subrole != Some(AX_STANDARD_WINDOW)
        // The screen-share "pill" has a "Window" title.
        && (title.is_empty() || title == "Window")
    {
        return Err("buttonless unfocused element (keyboard layout switch, context menu…)".into());
    }
    let ok = subrole == Some(AX_STANDARD_WINDOW)
        || subrole == Some(AX_DIALOG) // native file picker
        || subrole == Some(AX_FLOATING_WINDOW) // Telegram image viewer
        || (id == Some(KnownApp::Finder) && subrole == Some("Quick Look"));
    if ok {
        Ok(())
    } else {
        Err(format!("subrole {subrole:?} is not a window subrole"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn std_window() -> AxWindowAttrs {
        AxWindowAttrs {
            subrole: Some(AX_STANDARD_WINDOW.into()),
            title: Some("Untitled".into()),
            focused: Some(true),
            main: Some(true),
            close_button: Some(ButtonAttrs {
                enabled: Some(true),
            }),
            fullscreen_button: Some(ButtonAttrs {
                enabled: Some(true),
            }),
            zoom_button: Some(ButtonAttrs {
                enabled: Some(true),
            }),
            minimize_button: Some(ButtonAttrs {
                enabled: Some(true),
            }),
            window_id: Some(42),
            app_focused_window_id: Some(42),
            ..Default::default()
        }
    }

    fn kind(a: &AxWindowAttrs, bundle: Option<&str>, level: Option<WindowLevel>) -> WindowKind {
        classify(&ClassifyInput {
            attrs: a,
            bundle_id: bundle,
            activation_policy: ActivationPolicy::Regular,
            window_level: level,
        })
        .kind
    }

    #[test]
    fn standard_window_tiles() {
        assert_eq!(
            kind(
                &std_window(),
                Some("com.apple.TextEdit"),
                Some(WindowLevel::Normal)
            ),
            WindowKind::Tileable
        );
    }

    #[test]
    fn no_fullscreen_button_floats() {
        let mut a = std_window();
        a.fullscreen_button = Some(ButtonAttrs {
            enabled: Some(false),
        });
        assert_eq!(
            kind(&a, Some("com.apple.calculator"), None),
            WindowKind::Dialog
        );
        // ...unless the app is known to hide it
        assert_eq!(
            kind(&a, Some("net.kovidgoyal.kitty"), None),
            WindowKind::Tileable
        );
    }

    #[test]
    fn dialog_subrole_floats() {
        let mut a = std_window();
        a.subrole = Some(AX_DIALOG.into());
        assert_eq!(kind(&a, None, None), WindowKind::Dialog);
    }

    #[test]
    fn buttonless_unfocused_is_popup() {
        let a = AxWindowAttrs {
            subrole: Some(AX_DIALOG.into()),
            title: Some(String::new()),
            focused: Some(false),
            main: Some(false),
            window_id: Some(7),
            app_focused_window_id: Some(8),
            ..Default::default()
        };
        assert_eq!(kind(&a, None, None), WindowKind::Popup);
    }

    #[test]
    fn unknown_subrole_is_popup() {
        let mut a = std_window();
        a.subrole = Some("AXUnknown".into());
        assert_eq!(kind(&a, None, None), WindowKind::Popup);
    }

    #[test]
    fn chrome_non_normal_level_is_popup() {
        assert_eq!(
            kind(
                &std_window(),
                Some("com.google.Chrome"),
                Some(WindowLevel::Other(101))
            ),
            WindowKind::Popup
        );
    }

    #[test]
    fn finder_quick_look_is_window() {
        let mut a = std_window();
        a.subrole = Some("Quick Look".into());
        assert_eq!(kind(&a, Some("com.apple.finder"), None), WindowKind::Dialog);
        assert_eq!(kind(&a, Some("com.apple.Preview"), None), WindowKind::Popup);
    }

    #[test]
    fn ghostty_quick_terminal_is_popup() {
        let mut a = std_window();
        a.identifier = Some("com.mitchellh.ghostty.quickTerminal".into());
        assert_eq!(
            kind(&a, Some("com.mitchellh.ghostty"), None),
            WindowKind::Popup
        );
    }
}
