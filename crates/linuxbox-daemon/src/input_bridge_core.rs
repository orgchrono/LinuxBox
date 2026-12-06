#![forbid(unsafe_code)]
//! Pure FCIS wire parsers for UDP (:8086), ADB `linuxbox:input`, `adb shell input`, and HTTP JSON.

use serde_json::Value;

use crate::input_keycodes_core::{
    BTN_MIDDLE_CODE, android_keycode_to_evdev, gamepad_axis_to_spec, gamepad_button_to_code,
    gamepad_dpad_to_hat, named_key_to_code,
};
use crate::ir_uinput::{BTN_LEFT_CODE, BTN_RIGHT_CODE};
use crate::web_core::constant_time_eq;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Release,
    Press,
    Tap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputCommand {
    Ping,
    MouseMove { dx: i32, dy: i32 },
    MouseWheel { delta: i32 },
    MouseButton { code: u16, action: KeyAction },
    Key { code: u16, action: KeyAction },
    TypeText(String),
    GamepadButton { code: u16, pressed: bool },
    GamepadAxis { code: u16, value: i32 },
}

impl KeyAction {
    #[must_use]
    pub const fn as_code(self) -> &'static str {
        match self {
            Self::Release => "0",
            Self::Press => "1",
            Self::Tap => "2",
        }
    }
}

impl InputCommand {
    #[must_use]
    pub fn to_wire_line(&self) -> String {
        match self {
            Self::Ping => "PING".to_string(),
            Self::MouseMove { dx, dy } => format!("M {dx} {dy}"),
            Self::MouseWheel { delta } => format!("W {delta}"),
            Self::MouseButton { code, action } => {
                let name = match *code {
                    BTN_LEFT_CODE => "left",
                    BTN_RIGHT_CODE => "right",
                    _ => "middle",
                };
                format!("B {name} {}", action.as_code())
            }
            Self::Key { code, action } => format!("K ev:{code} {}", action.as_code()),
            Self::TypeText(txt) => format!("T {txt}"),
            Self::GamepadButton { code, pressed } => format!("G ev:{code} {}", u8::from(*pressed)),
            Self::GamepadAxis { code, value } => format!("A ev:{code} {value}"),
        }
    }
}

fn parse_action_flag(raw: &str) -> Result<KeyAction, &'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "0" | "up" | "release" => Ok(KeyAction::Release),
        "1" | "down" | "press" => Ok(KeyAction::Press),
        "2" | "tap" | "click" => Ok(KeyAction::Tap),
        _ => Err("invalid action"),
    }
}

fn mouse_btn_code(name: &str) -> Option<u16> {
    match name.trim().to_ascii_lowercase().as_str() {
        "left" => Some(BTN_LEFT_CODE),
        "right" => Some(BTN_RIGHT_CODE),
        "middle" => Some(BTN_MIDDLE_CODE),
        _ => None,
    }
}

fn truncate_text(raw: &str, max_chars: usize) -> String {
    raw.chars().take(max_chars).collect()
}

pub fn parse_line_command(line: &str) -> Result<InputCommand, &'static str> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err("empty command");
    }
    let (op, rest) = match trimmed.split_once(char::is_whitespace) {
        Some((a, b)) => (a, b.trim_start()),
        None => (trimmed, ""),
    };
    match op.to_ascii_uppercase().as_str() {
        "PING" => Ok(InputCommand::Ping),
        "M" => {
            let mut it = rest.split_whitespace();
            let dx = it.next().and_then(|s| s.parse::<i32>().ok()).ok_or("bad dx")?;
            let dy = it.next().and_then(|s| s.parse::<i32>().ok()).ok_or("bad dy")?;
            Ok(InputCommand::MouseMove { dx: dx.clamp(-127, 127), dy: dy.clamp(-127, 127) })
        }
        "W" => {
            let d = rest.split_whitespace().next().and_then(|s| s.parse::<i32>().ok()).ok_or("bad wheel")?;
            Ok(InputCommand::MouseWheel { delta: d.clamp(-16, 16) })
        }
        "B" => {
            let mut it = rest.split_whitespace();
            let btn = it.next().and_then(mouse_btn_code).ok_or("bad button")?;
            let action = parse_action_flag(it.next().unwrap_or("2"))?;
            Ok(InputCommand::MouseButton { code: btn, action })
        }
        "K" => {
            let mut it = rest.split_whitespace();
            let k = it.next().ok_or("missing key")?;
            let code = k
                .strip_prefix("ev:")
                .and_then(|n| n.parse::<u16>().ok())
                .or_else(|| named_key_to_code(k))
                .or_else(|| android_keycode_to_evdev(k))
                .ok_or("unknown key")?;
            let action = parse_action_flag(it.next().unwrap_or("2"))?;
            Ok(InputCommand::Key { code, action })
        }
        "T" => {
            if rest.is_empty() {
                return Err("empty text");
            }
            Ok(InputCommand::TypeText(truncate_text(rest, 160)))
        }
        "G" => parse_gamepad_token(rest),
        "A" => {
            let mut it = rest.split_whitespace();
            let axis = it.next().ok_or("missing axis")?;
            let val = it.next().and_then(|s| s.parse::<i32>().ok()).ok_or("bad axis value")?;
            if let Some(raw_code) = axis.strip_prefix("ev:").and_then(|n| n.parse::<u16>().ok()) {
                return Ok(InputCommand::GamepadAxis {
                    code: raw_code,
                    value: val.clamp(-32_768, 32_767),
                });
            }
            let (code, min_v, max_v) = gamepad_axis_to_spec(axis).ok_or("unknown axis")?;
            Ok(InputCommand::GamepadAxis { code, value: val.clamp(min_v, max_v) })
        }
        _ => Err("unknown op"),
    }
}

fn parse_gamepad_token(rest: &str) -> Result<InputCommand, &'static str> {
    let mut it = rest.split_whitespace();
    let btn = it.next().ok_or("missing gamepad button")?;
    let pressed = match it.next().unwrap_or("1").trim() {
        "1" | "true" | "down" => true,
        "0" | "false" | "up" => false,
        _ => return Err("bad gamepad state"),
    };
    if let Some((axis_code, val)) = gamepad_dpad_to_hat(btn, pressed) {
        return Ok(InputCommand::GamepadAxis { code: axis_code, value: val });
    }
    let code = btn
        .strip_prefix("ev:")
        .and_then(|n| n.parse::<u16>().ok())
        .or_else(|| gamepad_button_to_code(btn))
        .ok_or("unknown gamepad button")?;
    Ok(InputCommand::GamepadButton { code, pressed })
}

pub fn parse_udp_command(raw: &[u8], expected_token: &str) -> Result<InputCommand, &'static str> {
    let text = std::str::from_utf8(raw).map_err(|_| "non-utf8 packet")?.trim();
    let (tok, rest) = text.split_once(char::is_whitespace).ok_or("missing token or op")?;
    if expected_token.is_empty() || !constant_time_eq(tok, expected_token) {
        return Err("unauthorized token");
    }
    parse_line_command(rest)
}

fn unquote_shell_arg(raw: &str) -> String {
    let t = raw.trim();
    if t.len() >= 2 && ((t.starts_with('\'') && t.ends_with('\'')) || (t.starts_with('"') && t.ends_with('"'))) {
        return t[1..t.len() - 1].to_string();
    }
    t.to_string()
}

pub fn parse_adb_input_args(raw: &str) -> Result<InputCommand, &'static str> {
    let trimmed = raw.trim();
    let body = trimmed.strip_prefix("input ").map_or(trimmed, str::trim_start);
    let (sub, rest) = match body.split_once(char::is_whitespace) {
        Some((a, b)) => (a, b.trim()),
        None => (body, ""),
    };
    match sub.to_ascii_lowercase().as_str() {
        "keyevent" => {
            let mut tok = rest.split_whitespace();
            if tok.clone().next() == Some("--longpress") {
                tok.next();
            }
            let kc = tok.next().ok_or("missing keycode")?;
            let code = android_keycode_to_evdev(kc).ok_or("unknown android keycode")?;
            Ok(InputCommand::Key { code, action: KeyAction::Tap })
        }
        "text" => {
            if rest.is_empty() {
                return Err("empty input text");
            }
            let unescaped = unquote_shell_arg(rest).replace("%s", " ");
            Ok(InputCommand::TypeText(truncate_text(&unescaped, 160)))
        }
        "mouse" => parse_line_command(&format!("M {rest}")),
        "click" => parse_line_command(&format!("B {rest}")),
        "wheel" => parse_line_command(&format!("W {rest}")),
        "key" => parse_line_command(&format!("K {rest}")),
        "gamepad" => parse_line_command(&format!("G {rest}")),
        "axis" => parse_line_command(&format!("A {rest}")),
        _ => parse_line_command(body),
    }
}

pub fn parse_json_command(val: &Value) -> Result<InputCommand, &'static str> {
    let kind = val.get("kind").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    match kind.as_str() {
        "move" => {
            let dx = i32::try_from(val.get("dx").and_then(Value::as_i64).unwrap_or(0)).unwrap_or(0);
            let dy = i32::try_from(val.get("dy").and_then(Value::as_i64).unwrap_or(0)).unwrap_or(0);
            Ok(InputCommand::MouseMove { dx: dx.clamp(-127, 127), dy: dy.clamp(-127, 127) })
        }
        "wheel" => {
            let d = i32::try_from(val.get("delta").and_then(Value::as_i64).unwrap_or(0)).unwrap_or(0);
            Ok(InputCommand::MouseWheel { delta: d.clamp(-16, 16) })
        }
        "click" => {
            let btn = val.get("button").and_then(Value::as_str).and_then(mouse_btn_code).ok_or("bad button")?;
            let action = parse_action_flag(val.get("action").and_then(Value::as_str).unwrap_or("tap"))?;
            Ok(InputCommand::MouseButton { code: btn, action })
        }
        "key" => {
            let k = val.get("key").and_then(Value::as_str).ok_or("missing key")?;
            let code = named_key_to_code(k).or_else(|| android_keycode_to_evdev(k)).ok_or("unknown key")?;
            let action = parse_action_flag(val.get("action").and_then(Value::as_str).unwrap_or("tap"))?;
            Ok(InputCommand::Key { code, action })
        }
        "text" => {
            let txt = val.get("text").and_then(Value::as_str).unwrap_or("");
            if txt.is_empty() { return Err("empty text"); }
            Ok(InputCommand::TypeText(truncate_text(txt, 160)))
        }
        "gamepad" => {
            let btn = val.get("button").and_then(Value::as_str).ok_or("missing button")?;
            let pressed = val.get("pressed").and_then(Value::as_bool).unwrap_or(true);
            parse_gamepad_token(&format!("{btn} {}", u8::from(pressed)))
        }
        "axis" => {
            let axis = val.get("axis").and_then(Value::as_str).ok_or("missing axis")?;
            let v = i32::try_from(val.get("value").and_then(Value::as_i64).unwrap_or(0)).unwrap_or(0);
            let (code, min_v, max_v) = gamepad_axis_to_spec(axis).ok_or("unknown axis")?;
            Ok(InputCommand::GamepadAxis { code, value: v.clamp(min_v, max_v) })
        }
        _ => Err("unsupported input kind"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_udp_line_adb_and_json_commands() {
        assert_eq!(parse_udp_command(b"tok123 PING\n", "tok123"), Ok(InputCommand::Ping));
        assert!(parse_udp_command(b"wrong PING", "tok123").is_err());
        assert_eq!(
            parse_udp_command(b"tok123 M 999 -5", "tok123"),
            Ok(InputCommand::MouseMove { dx: 127, dy: -5 })
        );
        assert_eq!(
            parse_adb_input_args("input keyevent KEYCODE_DPAD_UP"),
            Ok(InputCommand::Key { code: 103, action: KeyAction::Tap })
        );
        assert_eq!(
            parse_adb_input_args("input text \"hello%sworld\""),
            Ok(InputCommand::TypeText("hello world".into()))
        );
        assert_eq!(
            parse_json_command(&json!({"kind": "gamepad", "button": "a", "pressed": true})),
            Ok(InputCommand::GamepadButton { code: 0x130, pressed: true })
        );
        assert_eq!(
            parse_json_command(&json!({"kind": "gamepad", "button": "dpad_down", "pressed": true})),
            Ok(InputCommand::GamepadAxis { code: 0x11, value: 1 })
        );
    }
}
