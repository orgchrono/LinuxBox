#![forbid(unsafe_code)]
//! Pure FCIS Linux evdev keycode, ASCII US-QWERTY, Android keyevent, and gamepad tables.

pub const KEY_LEFTSHIFT: u16 = 42;
pub const BTN_MIDDLE_CODE: u16 = 0x112;

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const KEYBOARD_EXTRA_CODES: &[u16] = &[
    128, // KEY_STOP
    139, // KEY_MENU
    158, // KEY_BACK
    163, // KEY_NEXTSONG
    164, // KEY_PLAYPAUSE
    165, // KEY_PREVIOUSSONG
    168, // KEY_REWIND
    208, // KEY_FASTFORWARD
    352, // KEY_OK
    358, // KEY_INFO
    370, // KEY_SUBTITLE
];

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const GAMEPAD_BUTTON_CODES: &[u16] = &[
    0x130, // BTN_SOUTH (A)
    0x131, // BTN_EAST (B)
    0x133, // BTN_NORTH (X)
    0x134, // BTN_WEST (Y)
    0x136, // BTN_TL (LB)
    0x137, // BTN_TR (RB)
    0x13a, // BTN_SELECT
    0x13b, // BTN_START
    0x13c, // BTN_MODE
    0x13d, // BTN_THUMBL
    0x13e, // BTN_THUMBR
];

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const GAMEPAD_AXIS_SPECS: &[(u16, i32, i32)] = &[
    (0x00, -32_768, 32_767), // ABS_X
    (0x01, -32_768, 32_767), // ABS_Y
    (0x02, 0, 255),          // ABS_Z (LT)
    (0x03, -32_768, 32_767), // ABS_RX
    (0x04, -32_768, 32_767), // ABS_RY
    (0x05, 0, 255),          // ABS_RZ (RT)
    (0x10, -1, 1),           // ABS_HAT0X
    (0x11, -1, 1),           // ABS_HAT0Y
];

#[must_use]
pub fn named_key_to_code(name: &str) -> Option<u16> {
    let low = name.trim().to_ascii_lowercase();
    if low.len() == 1
        && let Some(ch) = low.chars().next()
        && let Some((code, false)) = ascii_char_to_keystroke(ch)
    {
        return Some(code);
    }
    Some(match low.as_str() {
        "esc" | "escape" => 1,
        "backspace" | "del" => 14,
        "tab" => 15,
        "enter" | "return" | "ok" | "select" => 28,
        "ctrl" | "lctrl" => 29,
        "shift" | "lshift" => KEY_LEFTSHIFT,
        "alt" | "lalt" => 56,
        "space" => 57,
        "f1" => 59,
        "f2" => 60,
        "f3" => 61,
        "f4" => 62,
        "f5" => 63,
        "f6" => 64,
        "f7" => 65,
        "f8" => 66,
        "f9" => 67,
        "f10" => 68,
        "f11" => 87,
        "f12" => 88,
        "home" => 102,
        "up" | "dpad_up" => 103,
        "pageup" | "pgup" => 104,
        "left" | "dpad_left" => 105,
        "right" | "dpad_right" => 106,
        "end" => 107,
        "down" | "dpad_down" => 108,
        "pagedown" | "pgdn" => 109,
        "delete" | "fwd_del" => 111,
        "mute" | "vol_mute" => 113,
        "vol_down" | "volume_down" => 114,
        "vol_up" | "volume_up" => 115,
        "power" => 116,
        "super" | "meta" | "win" => 125,
        "stop" => 128,
        "menu" | "context" => 139,
        "back" => 158,
        "next" => 163,
        "play_pause" | "playpause" | "play" | "pause" => 164,
        "prev" | "previous" => 165,
        "rewind" => 168,
        "fastforward" | "ff" => 208,
        "info" => 358,
        "subtitles" | "subs" => 370,
        _ => return None,
    })
}

#[must_use]
pub fn android_keycode_to_evdev(raw: &str) -> Option<u16> {
    let trimmed = raw.trim();
    if let Ok(num) = trimmed.parse::<u16>() {
        return Some(match num {
            3 | 122 => 102,
            4 => 158,
            7 => 11,
            8..=16 => num - 6,
            19 => 103,
            20 => 108,
            21 => 105,
            22 => 106,
            23 | 66 => 28,
            24 => 115,
            25 => 114,
            26 => 116,
            29..=54 => {
                let ch = char::from(b'a' + u8::try_from(num - 29).ok()?);
                return ascii_char_to_keystroke(ch).map(|(c, _)| c);
            }
            61 => 15,
            62 => 57,
            67 => 14,
            82 => 139,
            85 => 164,
            86 => 128,
            87 => 163,
            88 => 165,
            92 => 104,
            93 => 109,
            111 => 1,
            112 => 111,
            123 => 107,
            164 => 113,
            165 => 358,
            _ => return None,
        });
    }
    let up = trimmed.to_ascii_uppercase();
    let short = up.strip_prefix("KEYCODE_").unwrap_or(&up);
    let mapped = match short {
        "DPAD_CENTER" => "enter",
        "DEL" => "backspace",
        "FORWARD_DEL" => "delete",
        "MEDIA_PLAY_PAUSE" => "play_pause",
        "MEDIA_STOP" => "stop",
        "MEDIA_NEXT" => "next",
        "MEDIA_PREVIOUS" => "prev",
        "PAGE_UP" => "pageup",
        "PAGE_DOWN" => "pagedown",
        "MOVE_HOME" => "home",
        "MOVE_END" => "end",
        other => return named_key_to_code(other),
    };
    named_key_to_code(mapped)
}

#[must_use]
pub fn ascii_char_to_keystroke(ch: char) -> Option<(u16, bool)> {
    let code = match ch {
        'a' | 'A' => 30, 'b' | 'B' => 48, 'c' | 'C' => 46, 'd' | 'D' => 32, 'e' | 'E' => 18,
        'f' | 'F' => 33, 'g' | 'G' => 34, 'h' | 'H' => 35, 'i' | 'I' => 23, 'j' | 'J' => 36,
        'k' | 'K' => 37, 'l' | 'L' => 38, 'm' | 'M' => 50, 'n' | 'N' => 49, 'o' | 'O' => 24,
        'p' | 'P' => 25, 'q' | 'Q' => 16, 'r' | 'R' => 19, 's' | 'S' => 31, 't' | 'T' => 20,
        'u' | 'U' => 22, 'v' | 'V' => 47, 'w' | 'W' => 17, 'x' | 'X' => 45, 'y' | 'Y' => 21,
        'z' | 'Z' => 44,
        '1' | '!' => 2, '2' | '@' => 3, '3' | '#' => 4, '4' | '$' => 5, '5' | '%' => 6,
        '6' | '^' => 7, '7' | '&' => 8, '8' | '*' => 9, '9' | '(' => 10, '0' | ')' => 11,
        '-' | '_' => 12, '=' | '+' => 13, '[' | '{' => 26, ']' | '}' => 27, ';' | ':' => 39,
        '\'' | '"' => 40, '`' | '~' => 41, '\\' | '|' => 43, ',' | '<' => 51, '.' | '>' => 52,
        '/' | '?' => 53, ' ' => 57, '\n' => 28, '\t' => 15,
        _ => return None,
    };
    let shifted = ch.is_ascii_uppercase()
        || "!@#$%^&*()_+{}|:\"~<>?".contains(ch);
    Some((code, shifted))
}

#[must_use]
pub fn gamepad_button_to_code(name: &str) -> Option<u16> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "a" | "south" | "cross" => 0x130,
        "b" | "east" | "circle" => 0x131,
        "x" | "north" | "triangle" => 0x133,
        "y" | "west" | "square" => 0x134,
        "lb" | "l1" | "tl" => 0x136,
        "rb" | "r1" | "tr" => 0x137,
        "select" | "back" => 0x13a,
        "start" | "menu" => 0x13b,
        "mode" | "guide" | "xbox" => 0x13c,
        "thumbl" | "l3" => 0x13d,
        "thumbr" | "r3" => 0x13e,
        _ => return None,
    })
}

#[must_use]
pub fn gamepad_dpad_to_hat(name: &str, pressed: bool) -> Option<(u16, i32)> {
    let val = |dir: i32| if pressed { dir } else { 0 };
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "dpad_left" => (0x10, val(-1)),
        "dpad_right" => (0x10, val(1)),
        "dpad_up" => (0x11, val(-1)),
        "dpad_down" => (0x11, val(1)),
        _ => return None,
    })
}

#[must_use]
pub fn gamepad_axis_to_spec(name: &str) -> Option<(u16, i32, i32)> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "lx" => (0x00, -32_768, 32_767),
        "ly" => (0x01, -32_768, 32_767),
        "lt" => (0x02, 0, 255),
        "rx" => (0x03, -32_768, 32_767),
        "ry" => (0x04, -32_768, 32_767),
        "rt" => (0x05, 0, 255),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_named_android_ascii_and_gamepad_codes() {
        assert_eq!(named_key_to_code("enter"), Some(28));
        assert_eq!(named_key_to_code("k"), Some(37));
        assert_eq!(android_keycode_to_evdev("KEYCODE_DPAD_UP"), Some(103));
        assert_eq!(android_keycode_to_evdev("19"), Some(103));
        assert_eq!(android_keycode_to_evdev("66"), Some(28));
        assert_eq!(ascii_char_to_keystroke('A'), Some((30, true)));
        assert_eq!(ascii_char_to_keystroke('a'), Some((30, false)));
        assert_eq!(gamepad_button_to_code("a"), Some(0x130));
        assert_eq!(gamepad_dpad_to_hat("dpad_up", true), Some((0x11, -1)));
        assert_eq!(gamepad_dpad_to_hat("dpad_up", false), Some((0x11, 0)));
        assert_eq!(gamepad_axis_to_spec("lt"), Some((0x02, 0, 255)));
    }
}
