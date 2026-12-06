//! Pure FCIS core for IR keymaps, packet decoding, and dual-mode action defaults.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap};

pub const EV_KEY: u16 = 0x01;
pub const EV_MSC: u16 = 0x04;
pub const MSC_SCAN: u16 = 0x04;
pub const LIRC_SCANCODE_FLAG_REPEAT: u16 = 2;

pub const KEY_ESC: u16 = 1;
pub const KEY_BACKSPACE: u16 = 14;
pub const KEY_ENTER: u16 = 28;
pub const KEY_F1: u16 = 59;
pub const KEY_F2: u16 = 60;
pub const KEY_F3: u16 = 61;
pub const KEY_F4: u16 = 62;
pub const KEY_F5: u16 = 63;
pub const KEY_F6: u16 = 64;
pub const KEY_F12: u16 = 88;
pub const KEY_HOME: u16 = 102;
pub const KEY_UP: u16 = 103;
pub const KEY_LEFT: u16 = 105;
pub const KEY_RIGHT: u16 = 106;
pub const KEY_DOWN: u16 = 108;
pub const KEY_MUTE: u16 = 113;
pub const KEY_VOLDOWN: u16 = 114;
pub const KEY_VOLUP: u16 = 115;
pub const KEY_POWER: u16 = 116;
pub const KEY_MENU: u16 = 139;
pub const KEY_SETUP: u16 = 141;
pub const KEY_SLEEP: u16 = 142;
pub const KEY_WAKEUP: u16 = 143;
pub const KEY_BACK: u16 = 158;
pub const KEY_PLAYPAUSE: u16 = 164;
pub const KEY_CONFIG: u16 = 171;
pub const BTN_MOUSE: u16 = 0x110;
pub const KEY_OK: u16 = 352;
pub const KEY_TV: u16 = 377;
pub const KEY_VIDEO: u16 = 393;

pub const LIRC_PACKET_BYTES: usize = 24;
#[cfg(target_pointer_width = "32")]
pub const INPUT_EVENT_BYTES: usize = 16;
#[cfg(target_pointer_width = "64")]
pub const INPUT_EVENT_BYTES: usize = 24;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LircScancode {
    pub timestamp: u64,
    pub flags: u16,
    pub rc_proto: u16,
    pub keycode: u32,
    pub scancode: u64,
}

const _: () = assert!(std::mem::size_of::<LircScancode>() == LIRC_PACKET_BYTES);

#[cfg(target_pointer_width = "32")]
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct RawInputEvent {
    pub tv_sec: u32,
    pub tv_usec: u32,
    pub ev_type: u16,
    pub code: u16,
    pub value: i32,
}

#[cfg(target_pointer_width = "64")]
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct RawInputEvent {
    pub tv_sec: i64,
    pub tv_usec: i64,
    pub ev_type: u16,
    pub code: u16,
    pub value: i32,
}

const _: () = assert!(std::mem::size_of::<RawInputEvent>() == INPUT_EVENT_BYTES);

pub const KEY_DEFS: &[(&str, u16)] = &[
    ("KEY_ESC", KEY_ESC), ("KEY_1", 2), ("KEY_2", 3), ("KEY_3", 4), ("KEY_4", 5),
    ("KEY_5", 6), ("KEY_6", 7), ("KEY_7", 8), ("KEY_8", 9), ("KEY_9", 10), ("KEY_0", 11),
    ("KEY_BACKSPACE", KEY_BACKSPACE), ("KEY_ENTER", KEY_ENTER), ("KEY_F1", KEY_F1),
    ("KEY_F2", KEY_F2), ("KEY_F3", KEY_F3), ("KEY_F4", KEY_F4), ("KEY_F5", KEY_F5),
    ("KEY_F6", KEY_F6), ("KEY_F7", 65), ("KEY_F8", 66), ("KEY_F9", 67), ("KEY_F10", 68),
    ("KEY_F11", 87), ("KEY_F12", KEY_F12), ("KEY_HOME", KEY_HOME), ("KEY_UP", KEY_UP),
    ("KEY_LEFT", KEY_LEFT), ("KEY_RIGHT", KEY_RIGHT), ("KEY_DOWN", KEY_DOWN),
    ("KEY_MUTE", KEY_MUTE), ("KEY_VOLUMEDOWN", KEY_VOLDOWN), ("KEY_VOLUMEUP", KEY_VOLUP),
    ("KEY_POWER", KEY_POWER), ("KEY_STOP", 128), ("KEY_MENU", KEY_MENU),
    ("KEY_SETUP", KEY_SETUP), ("KEY_SLEEP", KEY_SLEEP), ("KEY_WAKEUP", KEY_WAKEUP),
    ("KEY_BACK", KEY_BACK), ("KEY_NEXTSONG", 163), ("KEY_PLAYPAUSE", KEY_PLAYPAUSE),
    ("KEY_PREVIOUSSONG", 165), ("KEY_CONFIG", KEY_CONFIG), ("BTN_MOUSE", BTN_MOUSE),
    ("KEY_OK", KEY_OK), ("KEY_INFO", 358), ("KEY_TV", KEY_TV), ("KEY_TEXT", 388),
    ("KEY_VIDEO", KEY_VIDEO), ("KEY_CHANNELUP", 402), ("KEY_CHANNELDOWN", 403),
];

pub const PERF_HUD_DOUBLE_TAP_MS: u64 = 450;
pub const MOUSE_CLICK_DEBOUNCE_MS: u64 = 95;

/// Filters sysfs input nodes so `/dev/uinput` virtual devices and USB HID peripherals are never reopened by `ir-daemon`.
#[must_use]
pub fn is_board_ir_input_device(sys_real_path: &str, dev_name: &str, has_rc_parent: bool) -> bool {
    let real_low = sys_real_path.trim().to_ascii_lowercase();
    let name_low = dev_name.trim().to_ascii_lowercase();
    if real_low.contains("/virtual/")
        || real_low.contains("/usb")
        || name_low.starts_with("linuxbox")
        || name_low.contains("virtual")
    {
        return false;
    }
    if has_rc_parent {
        return true;
    }
    [
        "gpio-keys", "adc-keys", "rockchip_ir", "meson-ir", "sunxi-ir", "ir_recv", "ir-recv",
        "rc_core", "remote",
    ]
    .iter()
    .any(|tok| name_low.contains(tok))
}

/// Returns `true` when enough elapsed ms have passed since the previous mouse click.
#[must_use]
pub fn allow_mouse_click(prev_ms: Option<u64>, now_ms: u64, min_gap_ms: u64) -> bool {
    prev_ms.is_none_or(|prev| now_ms.saturating_sub(prev) >= min_gap_ms)
}

/// Returns `(true, None)` when two taps fall inside `window_ms`, else `(false, Some(now_ms))`.
#[must_use]
pub fn check_double_tap(prev_ms: Option<u64>, now_ms: u64, window_ms: u64) -> (bool, Option<u64>) {
    if let Some(prev) = prev_ms
        && now_ms >= prev
        && now_ms.saturating_sub(prev) <= window_ms
    {
        return (true, None);
    }
    (false, Some(now_ms))
}

pub fn keycode_by_name(name: &str) -> Option<u16> {
    KEY_DEFS.iter().find(|&&(k, _)| k == name).map(|&(_, code)| code)
}

pub fn keyname_by_code(code: u16) -> Option<&'static str> {
    KEY_DEFS.iter().find(|&&(_, c)| c == code).map(|&(name, _)| name)
}

pub fn normalize_scancode_hex(sc: u64) -> String {
    if sc <= 0x00FF_FFFF {
        format!("0x{sc:06x}")
    } else {
        format!("0x{sc:x}")
    }
}

/// Largest read length that is a whole multiple of `packet_sz` and fits in `buf_len`.
/// `/dev/lirc*` rejects non-multiple reads of `sizeof(struct lirc_scancode)` with `EINVAL`.
pub fn read_len_for(packet_sz: usize, buf_len: usize) -> usize {
    if packet_sz == 0 {
        return buf_len;
    }
    let whole = (buf_len / packet_sz) * packet_sz;
    if whole == 0 { packet_sz } else { whole }
}

pub fn parse_lirc_packets(data: &[u8], scancode_map: &HashMap<u64, u16>) -> Vec<(u64, u16, i32)> {
    let mut events = Vec::new();
    for c in data.as_chunks::<LIRC_PACKET_BYTES>().0 {
        let flags = u16::from_le_bytes([c[8], c[9]]);
        let keycode = u32::from_le_bytes([c[12], c[13], c[14], c[15]]);
        let scancode = u64::from_le_bytes([c[16], c[17], c[18], c[19], c[20], c[21], c[22], c[23]]);
        let val = if (flags & LIRC_SCANCODE_FLAG_REPEAT) != 0 { 2 } else { 1 };
        let code = if keycode != 0
            && let Ok(kc) = u16::try_from(keycode)
        {
            kc
        } else {
            scancode_map.get(&scancode).copied().unwrap_or(0)
        };
        events.push((scancode, code, val));
    }
    events
}

pub fn parse_input_events(data: &[u8]) -> Vec<(u16, u16, i32)> {
    let mut out = Vec::new();
    let off = INPUT_EVENT_BYTES - 8;
    for c in data.as_chunks::<INPUT_EVENT_BYTES>().0 {
        let ev_type = u16::from_le_bytes([c[off], c[off + 1]]);
        let code = u16::from_le_bytes([c[off + 2], c[off + 3]]);
        let value = i32::from_le_bytes([c[off + 4], c[off + 5], c[off + 6], c[off + 7]]);
        out.push((ev_type, code, value));
    }
    out
}

pub fn parse_u64_auto(raw: &str) -> Option<u64> {
    let t = raw.trim().trim_matches('"').trim_matches('\'');
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

pub fn parse_rc_keymap_str(txt: &str) -> Vec<(u64, u16)> {
    let mut entries = Vec::new();
    let mut in_scancodes = false;
    for raw in txt.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            in_scancodes = line == "[protocols.scancodes]";
            continue;
        }
        if !in_scancodes {
            continue;
        }
        let Some((left, right)) = line.split_once('=') else {
            continue;
        };
        let Some(sc) = parse_u64_auto(left) else {
            continue;
        };
        let kname = right.trim().trim_matches('"').trim_matches('\'');
        if let Some(code) = keycode_by_name(kname) {
            entries.push((sc, code));
        }
    }
    entries
}

pub struct ActionMaps {
    pub linuxtv: BTreeMap<String, String>,
    pub pcbox: BTreeMap<String, String>,
}

pub fn default_actions() -> ActionMaps {
    let mut linuxtv = BTreeMap::new();
    for (k, v) in [
        ("KEY_POWER", "power:standby_3tap_poweroff"), ("KEY_SLEEP", "power:standby_3tap_poweroff"),
        ("KEY_WAKEUP", "power:standby_3tap_poweroff"), ("KEY_F6", "mode:pcbox"),
        ("KEY_TV", "kodi:free_tv"), ("KEY_VIDEO", "kodi:search"), ("KEY_HOME", "kodi:home"),
        ("KEY_CONFIG", "kodi:settings"), ("KEY_SETUP", "kodi:settings"),
        ("KEY_MENU", "kodi:context_menu"), ("KEY_F1", "kodi:accounts"), ("KEY_F2", "kodi:ytfree"),
        ("KEY_F3", "kodi:disney"), ("KEY_F4", "led:cycle_preset"), ("KEY_TEXT", "kodi:subtitles"),
        ("KEY_BACKSPACE", "kodi:perf_hud"),
    ] {
        linuxtv.insert(k.to_string(), v.to_string());
    }
    let mut pcbox = BTreeMap::new();
    for (k, v) in [
        ("KEY_POWER", "power:standby_3tap_poweroff"), ("KEY_SLEEP", "power:standby_3tap_poweroff"),
        ("KEY_WAKEUP", "power:standby_3tap_poweroff"), ("KEY_F6", "pcbox:toggle_mouse"),
        ("KEY_F12", "pcbox:toggle_mouse"), ("KEY_TV", "mode:linuxtv"), ("KEY_VIDEO", "mode:linuxtv"),
        ("KEY_HOME", "pcbox:web_hub"), ("KEY_CONFIG", "pcbox:settings"),
        ("KEY_SETUP", "pcbox:settings"), ("KEY_MENU", "pcbox:app_menu"),
        ("KEY_F1", "pcbox:web_hub"), ("KEY_F2", "pcbox:browser"), ("KEY_F3", "pcbox:files"),
        ("KEY_F4", "led:cycle_preset"), ("KEY_BACKSPACE", "pcbox:perf_hud"),
    ] {
        pcbox.insert(k.to_string(), v.to_string());
    }
    ActionMaps { linuxtv, pcbox }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rc_keymap_and_lirc_and_input_packets() {
        let pairs = parse_rc_keymap_str(
            "[protocols]\nname = \"nec\"\n[protocols.scancodes]\n0x140 = \"KEY_POWER\"\n0x151 = \"KEY_UP\"\n",
        );
        assert_eq!(pairs, vec![(0x140, KEY_POWER), (0x151, KEY_UP)]);

        let map: HashMap<u64, u16> = pairs.into_iter().collect();
        let mut raw_lirc = [0u8; 24];
        raw_lirc[8..10].copy_from_slice(&1u16.to_le_bytes()); // toggle bit set -> key press (val=1)
        raw_lirc[16..24].copy_from_slice(&0x140u64.to_le_bytes());
        assert_eq!(parse_lirc_packets(&raw_lirc, &map), vec![(0x140, KEY_POWER, 1)]);

        let mut raw_ev = [0u8; INPUT_EVENT_BYTES];
        let off = INPUT_EVENT_BYTES - 8;
        raw_ev[off..off + 2].copy_from_slice(&EV_MSC.to_le_bytes());
        raw_ev[off + 2..off + 4].copy_from_slice(&MSC_SCAN.to_le_bytes());
        raw_ev[off + 4..off + 8].copy_from_slice(&0x151i32.to_le_bytes());
        assert_eq!(parse_input_events(&raw_ev), vec![(EV_MSC, MSC_SCAN, 0x151)]);
    }

    #[test]
    fn lirc_reads_are_whole_packets() {
        for buf in [24usize, 100, 512, 4096] {
            let n = read_len_for(LIRC_PACKET_BYTES, buf);
            assert_eq!(n % LIRC_PACKET_BYTES, 0);
            assert!(n >= LIRC_PACKET_BYTES);
        }
        assert_eq!(read_len_for(LIRC_PACKET_BYTES, 512), 504);
        assert_eq!(read_len_for(16, 512), 512);
        assert_eq!(read_len_for(0, 512), 512);
    }

    #[test]
    fn double_tap_triggers_only_inside_window() {
        let (hit1, st1) = check_double_tap(None, 1000, PERF_HUD_DOUBLE_TAP_MS);
        assert!(!hit1);
        assert_eq!(st1, Some(1000));
        let (hit2, st2) = check_double_tap(st1, 1300, PERF_HUD_DOUBLE_TAP_MS);
        assert!(hit2);
        assert_eq!(st2, None);
        let (hit3, st3) = check_double_tap(Some(1000), 1700, PERF_HUD_DOUBLE_TAP_MS);
        assert!(!hit3);
        assert_eq!(st3, Some(1700));
    }

    #[test]
    fn excludes_virtual_uinput_and_usb_from_ir_polling_and_debounces_clicks() {
        assert!(!is_board_ir_input_device("/sys/devices/virtual/input/input3", "LinuxBox IR Virtual Mouse", false));
        assert!(!is_board_ir_input_device("/sys/devices/virtual/input/input4", "LinuxBox Virtual Mouse & Keyboard", false));
        assert!(!is_board_ir_input_device("/sys/devices/virtual/input/input5", "LinuxBox Virtual Gamepad", false));
        assert!(!is_board_ir_input_device("/sys/devices/platform/usb1/1-1/input/input2", "Logitech USB Optical Mouse", false));
        assert!(is_board_ir_input_device("/sys/devices/platform/ir-receiver/rc/rc0/input0", "rockchip_ir_recv", true));
        assert!(is_board_ir_input_device("/sys/devices/platform/gpio-keys/input/input1", "gpio-keys", false));
        assert!(allow_mouse_click(None, 500, MOUSE_CLICK_DEBOUNCE_MS));
        assert!(!allow_mouse_click(Some(500), 560, MOUSE_CLICK_DEBOUNCE_MS));
        assert!(allow_mouse_click(Some(500), 595, MOUSE_CLICK_DEBOUNCE_MS));
    }
}
