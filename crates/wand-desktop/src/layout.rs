use std::collections::HashMap;

use xkbcommon::xkb;

use crate::KeyCode;
use crate::error::DesktopError;
use crate::keys::parse_key;

/// Characters this layout can type, mapped to an evdev code and whether Shift is held.
///
/// A character that is not in the map is pasted from the clipboard by the caller.
#[derive(Debug)]
pub struct LayoutMap {
    chars: HashMap<char, (KeyCode, bool)>,
}

impl LayoutMap {
    pub fn from_system() -> Result<Self, DesktopError> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "",
            "",
            "",
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .ok_or_else(|| DesktopError::new("could not load the keyboard layout"))?;
        let mut chars = HashMap::new();
        let min = keymap.min_keycode().raw();
        let max = keymap.max_keycode().raw();
        for code in min..=max {
            if code < 8 {
                continue;
            }
            let keycode = xkb::Keycode::new(code);
            for level in 0..2 {
                let syms = keymap.key_get_syms_by_level(keycode, 0, level);
                let Some(sym) = syms.first() else {
                    continue;
                };
                let utf = xkb::keysym_to_utf8(*sym);
                let mut letters = utf.chars();
                let Some(ch) = letters.next() else {
                    continue;
                };
                if letters.next().is_some() || !ch.is_ascii() {
                    continue;
                }
                let evdev = KeyCode::new((code - 8) as u16);
                chars.entry(ch).or_insert((evdev, level > 0));
            }
        }
        for (ch, name) in [('\n', "enter"), ('\t', "tab"), (' ', "space")] {
            if let Ok(code) = parse_key(name) {
                chars.entry(ch).or_insert((code, false));
            }
        }
        Ok(Self { chars })
    }

    #[cfg(test)]
    pub fn from_pairs(pairs: impl IntoIterator<Item = (char, KeyCode, bool)>) -> Self {
        let mut chars = HashMap::new();
        for (ch, code, shift) in pairs {
            chars.insert(ch, (code, shift));
        }
        Self { chars }
    }

    pub fn key_for(&self, ch: char) -> Option<(KeyCode, bool)> {
        self.chars.get(&ch).copied()
    }
}
