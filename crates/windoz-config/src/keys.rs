//! Key notation (`alt-shift-semicolon`) → `Hotkey`, with key-mapping presets.
//!
//! Key names and the dvorak/colemak presets are ported from AeroSpace (MIT),
//! `Sources/AppBundle/config/keysMap.swift`. Codes are macOS virtual key codes (`kVK_*` from
//! Carbon `Events.h`), i.e. physical key positions on an ANSI/ISO keyboard.

use std::collections::BTreeMap;
use windoz_types::{Hotkey, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyMappingPreset {
    Qwerty,
    Dvorak,
    Colemak,
}

impl KeyMappingPreset {
    pub fn parse(s: &str) -> Option<KeyMappingPreset> {
        match s {
            "qwerty" => Some(KeyMappingPreset::Qwerty),
            "dvorak" => Some(KeyMappingPreset::Dvorak),
            "colemak" => Some(KeyMappingPreset::Colemak),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            KeyMappingPreset::Qwerty => "qwerty",
            KeyMappingPreset::Dvorak => "dvorak",
            KeyMappingPreset::Colemak => "colemak",
        }
    }
}

/// `kVK_*` virtual key codes.
pub mod kvk {
    pub const A: u16 = 0x00;
    pub const S: u16 = 0x01;
    pub const D: u16 = 0x02;
    pub const F: u16 = 0x03;
    pub const H: u16 = 0x04;
    pub const G: u16 = 0x05;
    pub const Z: u16 = 0x06;
    pub const X: u16 = 0x07;
    pub const C: u16 = 0x08;
    pub const V: u16 = 0x09;
    pub const ISO_SECTION: u16 = 0x0A;
    pub const B: u16 = 0x0B;
    pub const Q: u16 = 0x0C;
    pub const W: u16 = 0x0D;
    pub const E: u16 = 0x0E;
    pub const R: u16 = 0x0F;
    pub const Y: u16 = 0x10;
    pub const T: u16 = 0x11;
    pub const N1: u16 = 0x12;
    pub const N2: u16 = 0x13;
    pub const N3: u16 = 0x14;
    pub const N4: u16 = 0x15;
    pub const N6: u16 = 0x16;
    pub const N5: u16 = 0x17;
    pub const EQUAL: u16 = 0x18;
    pub const N9: u16 = 0x19;
    pub const N7: u16 = 0x1A;
    pub const MINUS: u16 = 0x1B;
    pub const N8: u16 = 0x1C;
    pub const N0: u16 = 0x1D;
    pub const RIGHT_BRACKET: u16 = 0x1E;
    pub const O: u16 = 0x1F;
    pub const U: u16 = 0x20;
    pub const LEFT_BRACKET: u16 = 0x21;
    pub const I: u16 = 0x22;
    pub const P: u16 = 0x23;
    pub const RETURN: u16 = 0x24;
    pub const L: u16 = 0x25;
    pub const J: u16 = 0x26;
    pub const QUOTE: u16 = 0x27;
    pub const K: u16 = 0x28;
    pub const SEMICOLON: u16 = 0x29;
    pub const BACKSLASH: u16 = 0x2A;
    pub const COMMA: u16 = 0x2B;
    pub const SLASH: u16 = 0x2C;
    pub const N: u16 = 0x2D;
    pub const M: u16 = 0x2E;
    pub const PERIOD: u16 = 0x2F;
    pub const TAB: u16 = 0x30;
    pub const SPACE: u16 = 0x31;
    pub const GRAVE: u16 = 0x32;
    pub const DELETE: u16 = 0x33;
    pub const ESCAPE: u16 = 0x35;
    pub const F17: u16 = 0x40;
    pub const KEYPAD_DECIMAL: u16 = 0x41;
    pub const KEYPAD_MULTIPLY: u16 = 0x43;
    pub const KEYPAD_PLUS: u16 = 0x45;
    pub const KEYPAD_CLEAR: u16 = 0x47;
    pub const KEYPAD_DIVIDE: u16 = 0x4B;
    pub const KEYPAD_ENTER: u16 = 0x4C;
    pub const KEYPAD_MINUS: u16 = 0x4E;
    pub const F18: u16 = 0x4F;
    pub const F19: u16 = 0x50;
    pub const KEYPAD_EQUALS: u16 = 0x51;
    pub const KEYPAD_0: u16 = 0x52;
    pub const KEYPAD_1: u16 = 0x53;
    pub const KEYPAD_2: u16 = 0x54;
    pub const KEYPAD_3: u16 = 0x55;
    pub const KEYPAD_4: u16 = 0x56;
    pub const KEYPAD_5: u16 = 0x57;
    pub const KEYPAD_6: u16 = 0x58;
    pub const KEYPAD_7: u16 = 0x59;
    pub const F20: u16 = 0x5A;
    pub const KEYPAD_8: u16 = 0x5B;
    pub const KEYPAD_9: u16 = 0x5C;
    pub const F5: u16 = 0x60;
    pub const F6: u16 = 0x61;
    pub const F7: u16 = 0x62;
    pub const F3: u16 = 0x63;
    pub const F8: u16 = 0x64;
    pub const F9: u16 = 0x65;
    pub const F11: u16 = 0x67;
    pub const F13: u16 = 0x69;
    pub const F16: u16 = 0x6A;
    pub const F14: u16 = 0x6B;
    pub const F10: u16 = 0x6D;
    pub const F12: u16 = 0x6F;
    pub const F15: u16 = 0x71;
    pub const HOME: u16 = 0x73;
    pub const PAGE_UP: u16 = 0x74;
    pub const FORWARD_DELETE: u16 = 0x75;
    pub const F4: u16 = 0x76;
    pub const END: u16 = 0x77;
    pub const F2: u16 = 0x78;
    pub const PAGE_DOWN: u16 = 0x79;
    pub const F1: u16 = 0x7A;
    pub const LEFT_ARROW: u16 = 0x7B;
    pub const RIGHT_ARROW: u16 = 0x7C;
    pub const DOWN_ARROW: u16 = 0x7D;
    pub const UP_ARROW: u16 = 0x7E;
}

/// Key notation → key code for the default (qwerty) layout. Every key name from the comments in
/// AeroSpace's default config.
pub const QWERTY: &[(&str, u16)] = &[
    ("sectionSign", kvk::ISO_SECTION),
    ("0", kvk::N0),
    ("1", kvk::N1),
    ("2", kvk::N2),
    ("3", kvk::N3),
    ("4", kvk::N4),
    ("5", kvk::N5),
    ("6", kvk::N6),
    ("7", kvk::N7),
    ("8", kvk::N8),
    ("9", kvk::N9),
    ("minus", kvk::MINUS),
    ("equal", kvk::EQUAL),
    ("q", kvk::Q),
    ("w", kvk::W),
    ("e", kvk::E),
    ("r", kvk::R),
    ("t", kvk::T),
    ("y", kvk::Y),
    ("u", kvk::U),
    ("i", kvk::I),
    ("o", kvk::O),
    ("p", kvk::P),
    ("leftSquareBracket", kvk::LEFT_BRACKET),
    ("rightSquareBracket", kvk::RIGHT_BRACKET),
    ("backslash", kvk::BACKSLASH),
    ("a", kvk::A),
    ("s", kvk::S),
    ("d", kvk::D),
    ("f", kvk::F),
    ("g", kvk::G),
    ("h", kvk::H),
    ("j", kvk::J),
    ("k", kvk::K),
    ("l", kvk::L),
    ("semicolon", kvk::SEMICOLON),
    ("quote", kvk::QUOTE),
    ("z", kvk::Z),
    ("x", kvk::X),
    ("c", kvk::C),
    ("v", kvk::V),
    ("b", kvk::B),
    ("n", kvk::N),
    ("m", kvk::M),
    ("comma", kvk::COMMA),
    ("period", kvk::PERIOD),
    ("slash", kvk::SLASH),
    ("keypad0", kvk::KEYPAD_0),
    ("keypad1", kvk::KEYPAD_1),
    ("keypad2", kvk::KEYPAD_2),
    ("keypad3", kvk::KEYPAD_3),
    ("keypad4", kvk::KEYPAD_4),
    ("keypad5", kvk::KEYPAD_5),
    ("keypad6", kvk::KEYPAD_6),
    ("keypad7", kvk::KEYPAD_7),
    ("keypad8", kvk::KEYPAD_8),
    ("keypad9", kvk::KEYPAD_9),
    ("keypadClear", kvk::KEYPAD_CLEAR),
    ("keypadDecimalMark", kvk::KEYPAD_DECIMAL),
    ("keypadDivide", kvk::KEYPAD_DIVIDE),
    ("keypadEnter", kvk::KEYPAD_ENTER),
    ("keypadEqual", kvk::KEYPAD_EQUALS),
    ("keypadMinus", kvk::KEYPAD_MINUS),
    ("keypadMultiply", kvk::KEYPAD_MULTIPLY),
    ("keypadPlus", kvk::KEYPAD_PLUS),
    ("pageUp", kvk::PAGE_UP),
    ("pageDown", kvk::PAGE_DOWN),
    ("home", kvk::HOME),
    ("end", kvk::END),
    ("forwardDelete", kvk::FORWARD_DELETE),
    ("f1", kvk::F1),
    ("f2", kvk::F2),
    ("f3", kvk::F3),
    ("f4", kvk::F4),
    ("f5", kvk::F5),
    ("f6", kvk::F6),
    ("f7", kvk::F7),
    ("f8", kvk::F8),
    ("f9", kvk::F9),
    ("f10", kvk::F10),
    ("f11", kvk::F11),
    ("f12", kvk::F12),
    ("f13", kvk::F13),
    ("f14", kvk::F14),
    ("f15", kvk::F15),
    ("f16", kvk::F16),
    ("f17", kvk::F17),
    ("f18", kvk::F18),
    ("f19", kvk::F19),
    ("f20", kvk::F20),
    ("backtick", kvk::GRAVE),
    ("space", kvk::SPACE),
    ("enter", kvk::RETURN),
    ("esc", kvk::ESCAPE),
    ("backspace", kvk::DELETE),
    ("tab", kvk::TAB),
    ("left", kvk::LEFT_ARROW),
    ("down", kvk::DOWN_ARROW),
    ("up", kvk::UP_ARROW),
    ("right", kvk::RIGHT_ARROW),
];

/// Dvorak overrides on top of [`QWERTY`]: notation → physical (qwerty-position) key code.
const DVORAK: &[(&str, u16)] = &[
    ("leftSquareBracket", kvk::MINUS),
    ("rightSquareBracket", kvk::EQUAL),
    ("quote", kvk::Q),
    ("comma", kvk::W),
    ("period", kvk::E),
    ("p", kvk::R),
    ("y", kvk::T),
    ("f", kvk::Y),
    ("g", kvk::U),
    ("c", kvk::I),
    ("r", kvk::O),
    ("l", kvk::P),
    ("slash", kvk::LEFT_BRACKET),
    ("equal", kvk::RIGHT_BRACKET),
    ("backslash", kvk::BACKSLASH),
    ("a", kvk::A),
    ("o", kvk::S),
    ("e", kvk::D),
    ("u", kvk::F),
    ("i", kvk::G),
    ("d", kvk::H),
    ("h", kvk::J),
    ("t", kvk::K),
    ("n", kvk::L),
    ("s", kvk::SEMICOLON),
    ("minus", kvk::QUOTE),
    ("semicolon", kvk::Z),
    ("q", kvk::X),
    ("j", kvk::C),
    ("k", kvk::V),
    ("x", kvk::B),
    ("b", kvk::N),
    ("m", kvk::M),
    ("w", kvk::COMMA),
    ("v", kvk::PERIOD),
    ("z", kvk::SLASH),
];

/// Colemak overrides on top of [`QWERTY`].
const COLEMAK: &[(&str, u16)] = &[
    ("q", kvk::Q),
    ("w", kvk::W),
    ("f", kvk::E),
    ("p", kvk::R),
    ("g", kvk::T),
    ("j", kvk::Y),
    ("l", kvk::U),
    ("u", kvk::I),
    ("y", kvk::O),
    ("semicolon", kvk::P),
    ("leftSquareBracket", kvk::LEFT_BRACKET),
    ("rightSquareBracket", kvk::RIGHT_BRACKET),
    ("backslash", kvk::BACKSLASH),
    ("a", kvk::A),
    ("r", kvk::S),
    ("s", kvk::D),
    ("t", kvk::F),
    ("d", kvk::G),
    ("h", kvk::H),
    ("n", kvk::J),
    ("e", kvk::K),
    ("i", kvk::L),
    ("o", kvk::SEMICOLON),
    ("quote", kvk::QUOTE),
    ("z", kvk::Z),
    ("x", kvk::X),
    ("c", kvk::C),
    ("v", kvk::V),
    ("b", kvk::B),
    ("k", kvk::N),
    ("m", kvk::M),
    ("comma", kvk::COMMA),
    ("period", kvk::PERIOD),
    ("slash", kvk::SLASH),
];

/// Modifier names accepted in bindings.
pub const MODIFIERS: &[(&str, Modifiers)] = &[
    ("cmd", Modifiers::CMD),
    ("alt", Modifiers::ALT),
    ("ctrl", Modifiers::CTRL),
    ("shift", Modifiers::SHIFT),
];

/// Key code of a qwerty key name (`key-mapping.key-notation-to-key-code` values use these).
pub fn qwerty_key_code(name: &str) -> Option<u16> {
    QWERTY.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

/// Key code of a key name under a preset (without user overrides).
pub fn preset_key_code(name: &str, preset: KeyMappingPreset) -> Option<u16> {
    let overrides: &[(&str, u16)] = match preset {
        KeyMappingPreset::Qwerty => &[],
        KeyMappingPreset::Dvorak => DVORAK,
        KeyMappingPreset::Colemak => COLEMAK,
    };
    overrides
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| *c)
        .or_else(|| qwerty_key_code(name))
}

/// Qwerty name of a key code (for display).
pub fn key_code_name(code: u16) -> Option<&'static str> {
    QWERTY.iter().find(|(_, c)| *c == code).map(|(n, _)| *n)
}

/// Normalized description of a hotkey: `alt-ctrl-cmd-shift-<qwerty key name>` (AeroSpace's
/// `descriptionWithKeyCode` modifier order).
pub fn describe_hotkey(h: &Hotkey) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (name, m) in [
        ("alt", Modifiers::ALT),
        ("ctrl", Modifiers::CTRL),
        ("cmd", Modifiers::CMD),
        ("shift", Modifiers::SHIFT),
    ] {
        if h.modifiers.contains(m) {
            parts.push(name.to_string());
        }
    }
    parts.push(
        key_code_name(h.key_code)
            .map(str::to_string)
            .unwrap_or_else(|| format!("keycode{}", h.key_code)),
    );
    parts.join("-")
}

/// Parse `cmd-alt-ctrl-left` style notation. `overrides` = `key-mapping.key-notation-to-key-code`.
pub fn parse_hotkey(
    notation: &str,
    preset: KeyMappingPreset,
    overrides: &BTreeMap<String, u16>,
) -> Result<Hotkey, String> {
    // Ported from AeroSpace (MIT), HotkeyBinding.swift `parseBinding` (Swift's split drops empties).
    let parts: Vec<&str> = notation.split('-').filter(|p| !p.is_empty()).collect();
    let Some((key, mods)) = parts.split_last() else {
        return Err(format!("Can't parse the key in '{notation}' binding"));
    };
    let mut modifiers = Modifiers::empty();
    for m in mods {
        match MODIFIERS.iter().find(|(n, _)| n == m) {
            Some((_, flag)) => modifiers |= *flag,
            None => return Err(format!("Can't parse modifiers in '{notation}' binding")),
        }
    }
    let key_code = overrides
        .get(*key)
        .copied()
        .or_else(|| preset_key_code(key, preset))
        .ok_or_else(|| format!("Can't parse the key in '{notation}' binding"))?;
    Ok(Hotkey {
        key_code,
        modifiers,
    })
}
