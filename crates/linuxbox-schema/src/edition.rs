//! Built-in OS edition default boot mode enum (`linuxtv`, `pcbox`, `headless`, `libreelec`).

use serde::{Deserialize, Serialize};
use schemars::JsonSchema;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditionDefaultMode {
    #[default]
    Linuxtv,
    #[serde(alias = "desktop")]
    Pcbox,
    Headless,
    Libreelec,
}

impl EditionDefaultMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Linuxtv => "linuxtv",
            Self::Pcbox => "pcbox",
            Self::Headless => "headless",
            Self::Libreelec => "libreelec",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EditionSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub default_mode: EditionDefaultMode,
    #[serde(default)]
    pub rootfs_layers: Vec<String>,
    #[serde(default)]
    pub base_profiles: Vec<String>,
    #[serde(default)]
    pub supports_mode_switch: bool,
    #[serde(default = "default_builder_target")]
    pub builder_target: String,
    #[serde(default = "default_estimated_ram_mb")]
    pub estimated_ram_mb: u32,
}

fn default_builder_target() -> String {
    crate::defaults::DEFAULTS.defaults.edition.clone()
}

fn default_estimated_ram_mb() -> u32 {
    256
}
