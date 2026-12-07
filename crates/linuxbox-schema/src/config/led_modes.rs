//! Semantic power and network LED effect/mode enums serialized into device config.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PowerLedMode {
    #[default]
    GreenPure,
    LightGreenMix,
    Lime,
    Orange,
    RedWeak,
    RedStrong,
    Breathe,
    RedStandby,
    Off,
}

impl PowerLedMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GreenPure => "green_pure",
            Self::LightGreenMix => "light_green_mix",
            Self::Lime => "lime",
            Self::Orange => "orange",
            Self::RedWeak => "red_weak",
            Self::RedStrong => "red_strong",
            Self::Breathe => "breathe",
            Self::RedStandby => "red_standby",
            Self::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NetLedMode {
    #[default]
    Activity,
    ActivityOrange,
    SolidGreen,
    SolidLime,
    SolidYellow,
    SolidOrange,
    SolidRedWeak,
    SolidRedStrong,
    SolidRed,
    Off,
}

impl NetLedMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Activity => "activity",
            Self::ActivityOrange => "activity_orange",
            Self::SolidGreen => "solid_green",
            Self::SolidLime => "solid_lime",
            Self::SolidYellow => "solid_yellow",
            Self::SolidOrange => "solid_orange",
            Self::SolidRedWeak => "solid_red_weak",
            Self::SolidRedStrong => "solid_red_strong",
            Self::SolidRed => "solid_red",
            Self::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedEffect {
    #[default]
    Solid,
    Breathe,
    Heartbeat,
    DualWave,
    WarmShift,
    Candle,
    Semaphore,
    MaliFlag,
    Xmas,
}

impl LedEffect {
    pub const ALL: [Self; 9] = [
        Self::Solid,
        Self::Breathe,
        Self::Heartbeat,
        Self::DualWave,
        Self::WarmShift,
        Self::Candle,
        Self::Semaphore,
        Self::MaliFlag,
        Self::Xmas,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Breathe => "breathe",
            Self::Heartbeat => "heartbeat",
            Self::DualWave => "dual_wave",
            Self::WarmShift => "warm_shift",
            Self::Candle => "candle",
            Self::Semaphore => "semaphore",
            Self::MaliFlag => "mali_flag",
            Self::Xmas => "xmas",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedEffectSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
}

impl LedEffectSpeed {
    pub const ALL: [Self; 3] = [Self::Slow, Self::Normal, Self::Fast];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Slow => "slow",
            Self::Normal => "normal",
            Self::Fast => "fast",
        }
    }
}
