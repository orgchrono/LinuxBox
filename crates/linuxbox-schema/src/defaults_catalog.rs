use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StreamingPlatformSpec {
    pub id: String,
    pub name: String,
    pub addon_id: String,
    pub auth_kind: String,
    pub category: String,
    pub accent_hex: String,
    pub login_builtin: String,
    pub open_builtin: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub favorite_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SocPinSpec {
    pub chip: String,
    pub line: u32,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SocPinRef {
    pub chip: String,
    pub line: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SocProfileSpec {
    pub family: String,
    pub compatible_hints: Vec<String>,
    pub default_cpu_governor: String,
    pub default_gpu_governor: String,
    pub default_gpu_polling_ms: u32,
    pub default_cma_mb: u32,
    pub max_gpio_chips: u32,
    pub max_gpio_lines_per_chip: u32,
    #[serde(default)]
    pub default_kernel_modules: Vec<String>,
    #[serde(default)]
    pub default_ir_modules: Vec<String>,
    #[serde(default)]
    pub critical_bus_pins: Vec<SocPinSpec>,
    #[serde(default)]
    pub probe_blocked_pins: Vec<SocPinSpec>,
    #[serde(default)]
    pub known_led_candidates: Vec<SocPinRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ThemeSpec {
    pub id: String,
    pub name: String,
    pub e16_theme: String,
    pub kodi_colors: String,
    pub bg: String,
    pub panel: String,
    pub surface: String,
    pub surface_focus: String,
    pub track: String,
    pub border: String,
    pub accent: String,
    pub secondary: String,
    pub fg: String,
    pub muted: String,
    pub amber: String,
    pub red: String,
}
