use evdev::KeyCode;

use crate::error::DesktopError;

/// Names a key the script can press. The value is the evdev code.
pub fn parse_key(name: &str) -> Result<KeyCode, DesktopError> {
    key_code(name).ok_or_else(|| DesktopError::new(format!("unknown key {name}")))
}

pub fn parse_chord(combo: &str) -> Result<Vec<KeyCode>, DesktopError> {
    if combo.is_empty() {
        return Err(DesktopError::new("missing key chord"));
    }
    let mut keys = Vec::new();
    for part in combo.split('+') {
        if part.is_empty() {
            return Err(DesktopError::new(format!("empty key in chord {combo}")));
        }
        keys.push(parse_key(part)?);
    }
    if keys.len() < 2 {
        return Err(DesktopError::new(
            "a chord needs at least two keys, such as ctrl+t",
        ));
    }
    Ok(keys)
}

fn key_code(name: &str) -> Option<KeyCode> {
    let name = name.to_ascii_lowercase();
    let named = match name.as_str() {
        "enter" | "return" => Some(KeyCode::KEY_ENTER),
        "tab" => Some(KeyCode::KEY_TAB),
        "escape" | "esc" => Some(KeyCode::KEY_ESC),
        "backspace" => Some(KeyCode::KEY_BACKSPACE),
        "space" => Some(KeyCode::KEY_SPACE),
        "up" => Some(KeyCode::KEY_UP),
        "down" => Some(KeyCode::KEY_DOWN),
        "left" => Some(KeyCode::KEY_LEFT),
        "right" => Some(KeyCode::KEY_RIGHT),
        "ctrl" | "control" => Some(KeyCode::KEY_LEFTCTRL),
        "shift" => Some(KeyCode::KEY_LEFTSHIFT),
        "alt" => Some(KeyCode::KEY_LEFTALT),
        "super" | "meta" | "win" => Some(KeyCode::KEY_LEFTMETA),
        "f1" => Some(KeyCode::KEY_F1),
        "f2" => Some(KeyCode::KEY_F2),
        "f3" => Some(KeyCode::KEY_F3),
        "f4" => Some(KeyCode::KEY_F4),
        "f5" => Some(KeyCode::KEY_F5),
        "f6" => Some(KeyCode::KEY_F6),
        "f7" => Some(KeyCode::KEY_F7),
        "f8" => Some(KeyCode::KEY_F8),
        "f9" => Some(KeyCode::KEY_F9),
        "f10" => Some(KeyCode::KEY_F10),
        "f11" => Some(KeyCode::KEY_F11),
        "f12" => Some(KeyCode::KEY_F12),
        _ => None,
    };
    if let Some(code) = named {
        return Some(code);
    }
    let mut chars = name.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if ch.is_ascii_lowercase() {
        return Some(KeyCode::new(
            KeyCode::KEY_A.0 + (ch as u16 - u16::from(b'a')),
        ));
    }
    if ch.is_ascii_digit() {
        let code = if ch == '0' {
            KeyCode::KEY_0.0
        } else {
            KeyCode::KEY_1.0 + (ch as u16 - u16::from(b'1'))
        };
        return Some(KeyCode::new(code));
    }
    None
}

pub(crate) fn tracked_keys() -> evdev::AttributeSet<KeyCode> {
    let mut keys = evdev::AttributeSet::new();
    for name in [
        "enter",
        "tab",
        "esc",
        "backspace",
        "space",
        "up",
        "down",
        "left",
        "right",
        "ctrl",
        "shift",
        "alt",
        "super",
        "f1",
        "f2",
        "f3",
        "f4",
        "f5",
        "f6",
        "f7",
        "f8",
        "f9",
        "f10",
        "f11",
        "f12",
        "a",
        "b",
        "c",
        "d",
        "e",
        "f",
        "g",
        "h",
        "i",
        "j",
        "k",
        "l",
        "m",
        "n",
        "o",
        "p",
        "q",
        "r",
        "s",
        "t",
        "u",
        "v",
        "w",
        "x",
        "y",
        "z",
        "0",
        "1",
        "2",
        "3",
        "4",
        "5",
        "6",
        "7",
        "8",
        "9",
    ] {
        if let Some(code) = key_code(name) {
            keys.insert(code);
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_chords() {
        assert_eq!(parse_key("a").unwrap(), KeyCode::KEY_A);
        assert_eq!(parse_key("Enter").unwrap(), KeyCode::KEY_ENTER);
        assert_eq!(parse_key("0").unwrap(), KeyCode::KEY_0);
        assert_eq!(parse_key("1").unwrap(), KeyCode::KEY_1);
        assert!(parse_key("notakey").is_err());
        assert_eq!(parse_chord("ctrl+shift+t").unwrap().len(), 3);
        assert!(parse_chord("ctrl").is_err());
        assert!(parse_chord("ctrl++t").is_err());
    }
}
