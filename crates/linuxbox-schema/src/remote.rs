use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::defaults::DEFAULTS;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct RemoteActionsSpec {
    #[serde(default)]
    pub linuxtv: BTreeMap<String, String>,
    #[serde(default, alias = "desktop")]
    pub pcbox: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RemoteSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_protocol")]
    pub protocol: String,
    #[serde(default = "default_variant")]
    pub variant: String,
    #[serde(default = "default_keymap_file")]
    pub keymap_file: String,
    #[serde(default)]
    pub power_scancodes: Vec<u32>,
    #[serde(default)]
    pub scancodes: BTreeMap<String, String>,
    #[serde(default)]
    pub actions: RemoteActionsSpec,
}

fn default_protocol() -> String {
    DEFAULTS.ir.protocol.clone()
}

fn default_variant() -> String {
    DEFAULTS.ir.variant.clone()
}

fn default_keymap_file() -> String {
    DEFAULTS.defaults.keymap_file_fallback.clone()
}

impl RemoteSpec {
    #[must_use]
    pub fn render_rc_keymap_toml(&self) -> String {
        let mut out = String::new();
        let table_name = self.id.replace('-', "_");
        let _ = writeln!(out, "[[protocols]]");
        let _ = writeln!(out, "name = \"{table_name}\"");
        let _ = writeln!(out, "protocol = \"{}\"", self.protocol);
        let _ = writeln!(
            out,
            "variant = \"{}\"",
            if self.variant.trim().is_empty() {
                &self.protocol
            } else {
                &self.variant
            }
        );
        let _ = writeln!(out, "[protocols.scancodes]");
        for (sc, key) in &self.scancodes {
            let _ = writeln!(out, "{sc} = \"{key}\"");
        }
        out
    }

    #[must_use]
    pub fn merged_power_scancodes(&self, board_power: &[u32]) -> Vec<u32> {
        let mut seen = BTreeSet::new();
        for &c in board_power.iter().chain(self.power_scancodes.iter()) {
            seen.insert(c);
        }
        seen.into_iter().collect()
    }
}

#[must_use]
pub fn parse_hex_or_dec_u32(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if let Some(hex_part) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex_part, 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

pub const KNOWN_LINUX_KEY_NAMES: &[&str] = &[
    "KEY_ESC",
    "KEY_0",
    "KEY_1",
    "KEY_2",
    "KEY_3",
    "KEY_4",
    "KEY_5",
    "KEY_6",
    "KEY_7",
    "KEY_8",
    "KEY_9",
    "KEY_BACKSPACE",
    "KEY_ENTER",
    "KEY_F1",
    "KEY_F2",
    "KEY_F3",
    "KEY_F4",
    "KEY_F5",
    "KEY_F6",
    "KEY_F7",
    "KEY_F8",
    "KEY_F9",
    "KEY_F10",
    "KEY_F11",
    "KEY_F12",
    "KEY_HOME",
    "KEY_UP",
    "KEY_LEFT",
    "KEY_RIGHT",
    "KEY_DOWN",
    "KEY_MUTE",
    "KEY_VOLUMEDOWN",
    "KEY_VOLUMEUP",
    "KEY_POWER",
    "KEY_STOP",
    "KEY_MENU",
    "KEY_SETUP",
    "KEY_SLEEP",
    "KEY_WAKEUP",
    "KEY_BACK",
    "KEY_NEXTSONG",
    "KEY_PLAYPAUSE",
    "KEY_PREVIOUSSONG",
    "KEY_CONFIG",
    "BTN_MOUSE",
    "KEY_OK",
    "KEY_INFO",
    "KEY_TV",
    "KEY_TEXT",
    "KEY_VIDEO",
    "KEY_CHANNELUP",
    "KEY_CHANNELDOWN",
];
