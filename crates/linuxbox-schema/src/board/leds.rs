use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

fn sem_booting() -> String { "blink:green".into() }
fn sem_online() -> String { "green".into() }
fn sem_busy() -> String { "lime".into() }
fn sem_warning() -> String { "orange".into() }
fn sem_standby() -> String { "red_weak".into() }
fn sem_shutdown() -> String { "red_strong".into() }
fn sem_night() -> String { "off".into() }
fn sem_net_eth_idle() -> String { "net_green".into() }
fn sem_net_eth_txrx() -> String { "blink:net_green".into() }
fn sem_net_wifi_idle() -> String { "net_lime".into() }
fn sem_net_wifi_txrx() -> String { "blink:net_lime".into() }
fn sem_net_degraded() -> String { "net_orange".into() }
fn sem_net_down() -> String { "net_red_strong".into() }
fn sem_net_off() -> String { "net_off".into() }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedSemanticsSpec {
    #[serde(default = "sem_booting")]
    pub booting: String,
    #[serde(default = "sem_online")]
    pub online: String,
    #[serde(default = "sem_busy")]
    pub busy: String,
    #[serde(default = "sem_warning")]
    pub warning: String,
    #[serde(default = "sem_standby")]
    pub standby: String,
    #[serde(default = "sem_shutdown")]
    pub shutdown: String,
    #[serde(default = "sem_night")]
    pub night: String,
    #[serde(default = "sem_net_eth_idle", alias = "net_idle")]
    pub net_eth_idle: String,
    #[serde(default = "sem_net_eth_txrx", alias = "net_txrx")]
    pub net_eth_txrx: String,
    #[serde(default = "sem_net_wifi_idle")]
    pub net_wifi_idle: String,
    #[serde(default = "sem_net_wifi_txrx")]
    pub net_wifi_txrx: String,
    #[serde(default = "sem_net_degraded")]
    pub net_degraded: String,
    #[serde(default = "sem_net_down")]
    pub net_down: String,
    #[serde(default = "sem_net_off")]
    pub net_off: String,
}

impl LedSemanticsSpec {
    #[must_use]
    pub fn entries(&self) -> [(&'static str, &str); 14] {
        [
            ("booting", &self.booting),
            ("online", &self.online),
            ("busy", &self.busy),
            ("warning", &self.warning),
            ("standby", &self.standby),
            ("shutdown", &self.shutdown),
            ("night", &self.night),
            ("net_eth_idle", &self.net_eth_idle),
            ("net_eth_txrx", &self.net_eth_txrx),
            ("net_wifi_idle", &self.net_wifi_idle),
            ("net_wifi_txrx", &self.net_wifi_txrx),
            ("net_degraded", &self.net_degraded),
            ("net_down", &self.net_down),
            ("net_off", &self.net_off),
        ]
    }

    pub fn set_role(&mut self, role: &str, target: String) -> bool {
        let slot = match role {
            "booting" => &mut self.booting,
            "online" => &mut self.online,
            "busy" => &mut self.busy,
            "warning" => &mut self.warning,
            "standby" => &mut self.standby,
            "shutdown" => &mut self.shutdown,
            "night" => &mut self.night,
            "net_eth_idle" => &mut self.net_eth_idle,
            "net_eth_txrx" => &mut self.net_eth_txrx,
            "net_wifi_idle" => &mut self.net_wifi_idle,
            "net_wifi_txrx" => &mut self.net_wifi_txrx,
            "net_degraded" => &mut self.net_degraded,
            "net_down" => &mut self.net_down,
            "net_off" => &mut self.net_off,
            _ => return false,
        };
        *slot = target;
        true
    }
}

impl Default for LedSemanticsSpec {
    fn default() -> Self {
        Self {
            booting: sem_booting(),
            online: sem_online(),
            busy: sem_busy(),
            warning: sem_warning(),
            standby: sem_standby(),
            shutdown: sem_shutdown(),
            night: sem_night(),
            net_eth_idle: sem_net_eth_idle(),
            net_eth_txrx: sem_net_eth_txrx(),
            net_wifi_idle: sem_net_wifi_idle(),
            net_wifi_txrx: sem_net_wifi_txrx(),
            net_degraded: sem_net_degraded(),
            net_down: sem_net_down(),
            net_off: sem_net_off(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedRole {
    PowerOk,
    PowerStandby,
    NetLink,
    NetErr,
    IrLed,
}

impl LedRole {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PowerOk => "power_ok",
            Self::PowerStandby => "power_standby",
            Self::NetLink => "net_link",
            Self::NetErr => "net_err",
            Self::IrLed => "ir_led",
        }
    }

    #[must_use]
    pub fn default_window(self) -> LedGroup {
        match self {
            Self::PowerOk | Self::PowerStandby => LedGroup::Power,
            Self::NetLink | Self::NetErr => LedGroup::Net,
            Self::IrLed => LedGroup::Ir,
        }
    }

    #[must_use]
    pub fn default_channel(self) -> &'static str {
        match self {
            Self::PowerOk | Self::NetLink => "green",
            Self::PowerStandby | Self::NetErr | Self::IrLed => "red",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LedSpec {
    pub role: LedRole,
    pub label: String,
    pub chip: String,
    pub line: u32,
    #[serde(default)]
    pub active_low: bool,
    #[serde(default = "default_trigger")]
    pub default_trigger: String,
    /// Optical window/group this pin belongs to (inferred from `role` if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<LedGroup>,
    /// Physical color channel within the window (e.g. "green", "red"); inferred from `role` if omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Safe electrical drive state to turn this channel off (inferred from `active_low` if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_state: Option<PinDriveState>,
    /// Calibrated default PWM duty cycle (1..=99%) in normal mode (None = 100% continuous).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_duty: Option<u8>,
    /// Calibrated PWM duty cycle (1..=99%) for standby on this pin when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standby_duty: Option<u8>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

impl LedSpec {
    #[must_use]
    pub fn effective_window(&self) -> LedGroup {
        self.window.unwrap_or_else(|| self.role.default_window())
    }

    #[must_use]
    pub fn effective_channel(&self) -> &str {
        self.channel
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.role.default_channel())
    }

    #[must_use]
    pub fn effective_off_state(&self) -> PinDriveState {
        self.off_state.unwrap_or(if self.active_low {
            PinDriveState::High
        } else {
            PinDriveState::Low
        })
    }
}

fn default_trigger() -> String {
    crate::defaults::DEFAULTS.leds.default_trigger.clone()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PinDriveState {
    High,
    Low,
    Hiz,
}

impl PinDriveState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Low => "low",
            Self::Hiz => "hiz",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedPinDrive {
    pub chip: String,
    pub line: u32,
    pub state: PinDriveState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duty: Option<u8>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedGroup {
    #[default]
    Power,
    Net,
    Ir,
    All,
}

impl LedGroup {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Power => "power",
            Self::Net => "net",
            Self::Ir => "ir",
            Self::All => "all",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LedStatePreset {
    pub name: String,
    #[serde(default)]
    pub group: LedGroup,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub description: String,
    pub pins: Vec<LedPinDrive>,
}
