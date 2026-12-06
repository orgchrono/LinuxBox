use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::board::LedSemanticsSpec;

use super::led_modes::{LedEffect, LedEffectSpeed, NetLedMode, PowerLedMode};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedBehaviorPreset {
    #[default]
    Standard,
    Cinema,
    Stealth,
    NightDim,
    Diagnostic,
}

impl LedBehaviorPreset {
    pub const ALL: [Self; 5] = [
        Self::Standard,
        Self::Cinema,
        Self::Stealth,
        Self::NightDim,
        Self::Diagnostic,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Cinema => "cinema",
            Self::Stealth => "stealth",
            Self::NightDim => "night_dim",
            Self::Diagnostic => "diagnostic",
        }
    }

    #[must_use]
    pub fn description(self) -> &'static str {
        match self {
            Self::Standard => "Balanced default: green/lime/orange Power, subtle red_weak standby; Ethernet (green) vs Wi-Fi (lime) with TX/RX blink.",
            Self::Cinema => "Living room / TV: disables TX/RX blinking while keeping solid status colors and red_weak standby.",
            Self::Stealth => "Discreet / Bedroom: turns off Power (online & standby) and Net in normal use; illuminates only on busy, warning, link error, or shutdown.",
            Self::NightDim => "Soft night mode: no blinking and 35% global intensity while keeping standby red_weak readable.",
            Self::Diagnostic => "Diagnostic: highlights busy, warning, net_degraded, and net_down with blinking.",
        }
    }

    #[must_use]
    pub fn suggested_intensity_pct(self) -> Option<u8> {
        match self {
            Self::NightDim => Some(35),
            _ => None,
        }
    }

    #[must_use]
    pub fn suggested_standby_intensity_pct(self) -> Option<u8> {
        match self {
            Self::NightDim => Some(100),
            _ => None,
        }
    }

    #[must_use]
    pub fn role_overrides(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Standard => &[],
            Self::Cinema => &[
                ("booting", "green"),
                ("net_eth_txrx", "net_green"),
                ("net_wifi_txrx", "net_lime"),
            ],
            Self::Stealth => &[
                ("booting", "green"),
                ("online", "off"),
                ("standby", "off"),
                ("net_eth_idle", "net_off"),
                ("net_eth_txrx", "net_off"),
                ("net_wifi_idle", "net_off"),
                ("net_wifi_txrx", "net_off"),
            ],
            Self::NightDim => &[
                ("booting", "green"),
                ("net_eth_txrx", "net_green"),
                ("net_wifi_txrx", "net_lime"),
                ("standby", "red_weak"),
            ],
            Self::Diagnostic => &[
                ("busy", "blink:lime"),
                ("warning", "blink:orange"),
                ("net_degraded", "blink:net_orange"),
                ("net_down", "blink:net_red_strong"),
            ],
        }
    }

    #[must_use]
    pub fn apply_to(self, base: &LedSemanticsSpec) -> LedSemanticsSpec {
        let mut out = base.clone();
        for &(role, target) in self.role_overrides() {
            out.set_role(role, target.to_string());
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedSemanticsOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub booting: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub online: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standby: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shutdown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub night: Option<String>,
    #[serde(default, alias = "net_idle", skip_serializing_if = "Option::is_none")]
    pub net_eth_idle: Option<String>,
    #[serde(default, alias = "net_txrx", skip_serializing_if = "Option::is_none")]
    pub net_eth_txrx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_wifi_idle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_wifi_txrx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_degraded: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_down: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net_off: Option<String>,
}

impl LedSemanticsOverride {
    #[must_use]
    pub fn entries(&self) -> [(&'static str, Option<&str>); 14] {
        [
            ("booting", self.booting.as_deref()),
            ("online", self.online.as_deref()),
            ("busy", self.busy.as_deref()),
            ("warning", self.warning.as_deref()),
            ("standby", self.standby.as_deref()),
            ("shutdown", self.shutdown.as_deref()),
            ("night", self.night.as_deref()),
            ("net_eth_idle", self.net_eth_idle.as_deref()),
            ("net_eth_txrx", self.net_eth_txrx.as_deref()),
            ("net_wifi_idle", self.net_wifi_idle.as_deref()),
            ("net_wifi_txrx", self.net_wifi_txrx.as_deref()),
            ("net_degraded", self.net_degraded.as_deref()),
            ("net_down", self.net_down.as_deref()),
            ("net_off", self.net_off.as_deref()),
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LedUserConfig {
    /// Semantic behavior preset (standard, cinema, stealth, `night_dim`, diagnostic).
    #[serde(default)]
    pub preset: LedBehaviorPreset,
    #[serde(default)]
    pub power_mode: PowerLedMode,
    #[serde(default)]
    pub net_mode: NetLedMode,
    /// Global perceptual dimmer during normal operation (5..=100%).
    #[serde(default = "default_intensity")]
    pub intensity_pct: u8,
    /// Standby-specific dimmer (5..=100%). Overrides `intensity_pct` in standby when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standby_intensity_pct: Option<u8>,
    /// Animated visual effect in wake/online (solid, breathe, heartbeat, `dual_wave`, `warm_shift`, candle).
    #[serde(default)]
    pub effect: LedEffect,
    /// Animation speed (slow, normal, fast).
    #[serde(default)]
    pub effect_speed: LedEffectSpeed,
    /// Per-role semantic overrides (`[leds.semantics]`). Takes precedence over `preset`.
    #[serde(default)]
    pub semantics: LedSemanticsOverride,
}

impl LedUserConfig {
    #[must_use]
    pub fn resolve_semantics(&self, board_base: &LedSemanticsSpec) -> LedSemanticsSpec {
        let mut out = self.preset.apply_to(board_base);
        for (role, val) in self.semantics.entries() {
            if let Some(target) = val {
                out.set_role(role, target.to_string());
            }
        }
        out
    }

    #[must_use]
    pub fn effective_standby_intensity_pct(&self) -> Option<u8> {
        self.standby_intensity_pct
            .or_else(|| self.preset.suggested_standby_intensity_pct())
    }
}

impl Default for LedUserConfig {
    fn default() -> Self {
        Self {
            preset: LedBehaviorPreset::Standard,
            power_mode: PowerLedMode::GreenPure,
            net_mode: NetLedMode::Activity,
            intensity_pct: crate::defaults::DEFAULTS.leds.intensity_default_pct,
            standby_intensity_pct: None,
            effect: LedEffect::Solid,
            effect_speed: LedEffectSpeed::Normal,
            semantics: LedSemanticsOverride::default(),
        }
    }
}

fn default_intensity() -> u8 {
    crate::defaults::DEFAULTS.leds.intensity_default_pct
}
